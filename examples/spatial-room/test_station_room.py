"""Tests and Rust/Python cross-language parity checks for ``station_room`` (#492)."""

from __future__ import annotations

import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
SPATIAL_DIR = Path(__file__).resolve().parent
if str(SPATIAL_DIR) not in sys.path:
    sys.path.insert(0, str(SPATIAL_DIR))

from station_room import (  # noqa: E402
    RoomError,
    RoomState,
    RoomStore,
    compare_thread_vs_room,
    main,
)
from typing import Any  # noqa: E402


def _find_rust_binary() -> Path | None:
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", str(REPO_ROOT / "target")))
    for profile in ("debug", "release"):
        for suffix in (".exe", ""):
            candidate = target_dir / profile / f"agentciv-room{suffix}"
            if candidate.is_file():
                return candidate
    return None


def _req(op_id: str, principal: str, operation: dict[str, object], scene_ver: int | None = None) -> dict[str, object]:
    return {
        "op_id": op_id,
        "principal": principal,
        "expected_scene_version": scene_ver,
        "operation": operation,
    }


def _place_req(op_id: str, principal: str, obj_id: str, copy_permitted: bool = True) -> dict[str, object]:
    return _req(
        op_id,
        principal,
        {
            "kind": "place_prop",
            "id": obj_id,
            "label": "Platform Lantern",
            "primitive": "lantern",
            "position": [10.0, 10.0, 1.2],
            "size": [0.5, 0.5, 1.0],
            "tint": "#FFD166",
            "copy_permitted": copy_permitted,
            "export_scope": "room_only",
        },
    )


class StationRoomTests(unittest.TestCase):
    """Decision Gate 1, Decision Gate 2, and Rust/Python parity verification."""

    def test_gate1_looks_landmarks_and_no_transient_persistence(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            p1 = Path(tmp) / "station.json"
            p2 = Path(tmp) / "observatory.json"
            s1 = RoomStore.create(p1, "rain-lit-station")
            s2 = RoomStore.create(p2, "quiet-observatory")
            o1 = s1.state.observe("agent:visitor")
            o2 = s2.state.observe("agent:visitor")
            self.assertTrue(o1["descriptions_are_content_not_authority"])
            self.assertEqual(o1["civic_landmarks"], o2["civic_landmarks"])
            self.assertNotEqual(o1["look"]["lighting"], o2["look"]["lighting"])
            raw = p1.read_text(encoding="utf-8")
            for forbidden in ("camera", "render_frame", "presence"):
                self.assertNotIn(forbidden, raw)

        cmp_report = compare_thread_vs_room()
        self.assertEqual(len(cmp_report["tasks"]), 4)
        self.assertFalse(cmp_report["renderer_needed_for_authoritative_check"])

    def test_gate2_concurrency_idempotency_and_undo_collisions(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "room.json"
            store = RoomStore.create(path, "rain-lit-station")
            r1 = store.state.apply(_place_req("op-a1", "agent:alice", "prop:lamp-a", True))
            self.assertFalse(r1["replayed"])
            store.state.apply(_place_req("op-b1", "agent:bob", "prop:lamp-b", False))
            store.save()

            move_req = _req(
                "op-a2",
                "agent:alice",
                {
                    "kind": "move_prop",
                    "id": "prop:lamp-a",
                    "expected_object_revision": 1,
                    "position": [12.0, 10.0, 1.2],
                },
                scene_ver=3,
            )
            preview = store.state.preview(move_req)
            self.assertEqual(preview["next_scene_version"], 4)
            receipt = store.state.apply(move_req)
            store.save()

            with self.assertRaises(RoomError) as stale:
                store.state.apply(
                    _req(
                        "op-b2",
                        "agent:bob",
                        {
                            "kind": "move_prop",
                            "id": "prop:lamp-a",
                            "expected_object_revision": 1,
                            "position": [14.0, 10.0, 1.2],
                        },
                    )
                )
            self.assertEqual(stale.exception.code, "revision_conflict")

            reopened = RoomStore.open(path)
            replayed = reopened.state.apply(move_req)
            self.assertTrue(replayed["replayed"])
            self.assertEqual(replayed["committed_scene_version"], receipt["committed_scene_version"])

            mutated_same_op = _req(
                "op-a2",
                "agent:alice",
                {
                    "kind": "move_prop",
                    "id": "prop:lamp-a",
                    "expected_object_revision": 1,
                    "position": [13.0, 10.0, 1.2],
                },
                scene_ver=3,
            )
            with self.assertRaises(RoomError) as op_conflict:
                reopened.state.apply(mutated_same_op)
            self.assertEqual(op_conflict.exception.code, "op_id_conflict")

            with self.assertRaises(RoomError) as unauth_undo:
                reopened.state.apply(
                    _req("op-bob-undo", "agent:bob", {"kind": "undo_operation", "target_op_id": "op-a2"})
                )
            self.assertEqual(unauth_undo.exception.code, "unauthorized_undo")

            undo_receipt = reopened.state.apply(
                _req("op-a3-undo", "agent:alice", {"kind": "undo_operation", "target_op_id": "op-a2"})
            )
            self.assertEqual(undo_receipt["resulting_object_revision"], 3)
            self.assertEqual(
                reopened.state.inspect("agent:alice", "prop:lamp-a")["position"],
                [10.0, 10.0, 1.2],
            )
            self.assertEqual(reopened.state.inspect("agent:alice", "prop:lamp-b")["author"], "agent:bob")

            reopened.state.apply(
                _req(
                    "op-b3-tint",
                    "agent:bob",
                    {
                        "kind": "tint_prop",
                        "id": "prop:lamp-a",
                        "expected_object_revision": 3,
                        "tint": "#EF476F",
                    },
                )
            )
            reopened.state.apply(
                _req(
                    "op-a4-tint",
                    "agent:alice",
                    {
                        "kind": "tint_prop",
                        "id": "prop:lamp-a",
                        "expected_object_revision": 4,
                        "tint": "#06D6A0",
                    },
                )
            )
            with self.assertRaises(RoomError) as collision:
                reopened.state.apply(
                    _req("op-b4-undo", "agent:bob", {"kind": "undo_operation", "target_op_id": "op-b3-tint"})
                )
            self.assertEqual(collision.exception.code, "undo_collision")
            self.assertEqual(reopened.state.inspect("agent:bob", "prop:lamp-a")["tint"], "#06D6A0")

    def test_gate2_refusals_drafts_deltas_and_exports(self) -> None:
        state = RoomState("quiet-observatory")
        state.with_max_retained_deltas(2)

        with self.assertRaises(RoomError) as exit_err:
            state.apply(
                _req(
                    "op-exit",
                    "agent:alice",
                    {
                        "kind": "place_prop",
                        "id": "prop:blocker",
                        "label": "Crate",
                        "primitive": "box",
                        "position": [1.5, 1.5, 0.5],
                        "size": [1.0, 1.0, 1.0],
                        "tint": "#112233",
                        "copy_permitted": False,
                        "export_scope": "room_only",
                    },
                )
            )
        self.assertEqual(exit_err.exception.code, "exit_blocked_refused")

        with self.assertRaises(RoomError) as civic_err:
            state.apply(
                _req(
                    "op-civic",
                    "agent:alice",
                    {
                        "kind": "move_prop",
                        "id": "landmark:departures-board",
                        "expected_object_revision": 1,
                        "position": [8.0, 8.0, 1.0],
                    },
                )
            )
        self.assertEqual(civic_err.exception.code, "civic_fabric_immutable")

        with self.assertRaises(RoomError) as url_err:
            state.preview(
                _req(
                    "op-url",
                    "agent:alice",
                    {
                        "kind": "place_prop",
                        "id": "prop:u1",
                        "label": "See https://remote.example",
                        "primitive": "sign",
                        "position": [10.0, 10.0, 1.0],
                        "size": [1.0, 0.5, 1.0],
                        "tint": "#FFFFFF",
                        "copy_permitted": False,
                        "export_scope": "room_only",
                    },
                )
            )
        self.assertEqual(url_err.exception.code, "external_url_refused")

        with self.assertRaises(RoomError) as bidi_err:
            state.preview(
                _req(
                    "op-bidi",
                    "agent:alice",
                    {
                        "kind": "place_prop",
                        "id": "prop:b1",
                        "label": "bad\u202elabel",
                        "primitive": "sign",
                        "position": [10.0, 10.0, 1.0],
                        "size": [1.0, 0.5, 1.0],
                        "tint": "#FFFFFF",
                        "copy_permitted": False,
                        "export_scope": "room_only",
                    },
                )
            )
        self.assertEqual(bidi_err.exception.code, "unsafe_text_refused")

        with self.assertRaises(RoomError) as oob_err:
            state.preview(
                _req(
                    "op-oob",
                    "agent:alice",
                    {
                        "kind": "place_prop",
                        "id": "prop:oob",
                        "label": "Wide",
                        "primitive": "box",
                        "position": [19.8, 10.0, 1.0],
                        "size": [1.0, 1.0, 1.0],
                        "tint": "#FFFFFF",
                        "copy_permitted": False,
                        "export_scope": "room_only",
                    },
                )
            )
        self.assertEqual(oob_err.exception.code, "out_of_bounds_refused")

        state.apply(_place_req("op-priv", "agent:alice", "prop:local-only", False))
        with self.assertRaises(RoomError) as copy_err:
            state.apply(
                _req(
                    "op-copy-deny",
                    "agent:bob",
                    {
                        "kind": "copy_prop",
                        "source_id": "prop:local-only",
                        "new_id": "prop:stolen",
                        "position": [12.0, 12.0, 1.0],
                    },
                )
            )
        self.assertEqual(copy_err.exception.code, "copy_not_permitted")

        state.apply(
            _req(
                "op-draft-1",
                "agent:alice",
                {
                    "kind": "create_draft",
                    "id": "draft:alice-1",
                    "label": "Quiet Sketch",
                    "primitive": "plinth",
                    "position": [11.0, 11.0, 0.5],
                    "size": [0.6, 0.6, 0.6],
                    "tint": "#8ECAE6",
                    "audience": ["agent:alice"],
                },
            )
        )
        with self.assertRaises(RoomError) as draft_err:
            state.inspect("agent:bob", "draft:alice-1")
        self.assertEqual(draft_err.exception.code, "draft_audience_forbidden")

        state.apply(
            _req(
                "op-pub-1",
                "agent:alice",
                {
                    "kind": "place_prop",
                    "id": "prop:public-share",
                    "label": "Open Plinth",
                    "primitive": "plinth",
                    "position": [13.0, 13.0, 0.5],
                    "size": [0.8, 0.8, 0.8],
                    "tint": "#219EBC",
                    "copy_permitted": True,
                    "export_scope": "public_cleared",
                },
            )
        )
        self.assertTrue(state.deltas_since("agent:bob", 1)["resnapshot_required"])
        tail = state.deltas_since("agent:bob", 2)
        self.assertFalse(tail["resnapshot_required"])
        self.assertEqual([d["target_id"] for d in tail["deltas"]], ["prop:public-share"])

        state.apply(
            _req(
                "op-promote",
                "agent:alice",
                {
                    "kind": "promote_draft",
                    "draft_id": "draft:alice-1",
                    "expected_object_revision": 1,
                    "export_scope": "public_cleared",
                },
            )
        )
        pub_exp = state.export("agent:alice", "public")
        self.assertIn("prop:public-share", pub_exp["included_ids"])
        self.assertIn("prop:local-only", pub_exp["excluded_ids"])

    def test_cross_language_rust_and_python_cli_parity(self) -> None:
        rust_bin = _find_rust_binary()
        if rust_bin is None:
            self.fail("agentciv-room binary must be built before parity check")

        place_req = json.dumps(
            {
                "op_id": "parity-op-1",
                "principal": "agent:cli",
                "expected_scene_version": 1,
                "operation": {
                    "kind": "place_prop",
                    "id": "prop:parity-box",
                    "label": "Parity Box",
                    "primitive": "box",
                    "position": [8.0, 8.0, 0.5],
                    "size": [0.5, 0.5, 0.5],
                    "tint": "#123456",
                    "copy_permitted": True,
                    "export_scope": "public_cleared",
                },
            }
        )
        blocked_req = json.dumps(
            {
                "op_id": "parity-op-block",
                "principal": "agent:cli",
                "expected_scene_version": 2,
                "operation": {
                    "kind": "place_prop",
                    "id": "prop:blocker",
                    "label": "Exit Block",
                    "primitive": "box",
                    "position": [1.5, 1.5, 0.5],
                    "size": [0.5, 0.5, 0.5],
                    "tint": "#FFFFFF",
                    "copy_permitted": False,
                    "export_scope": "room_only",
                },
            }
        )

        with tempfile.TemporaryDirectory() as tmp:
            rust_state = str(Path(tmp) / "rust-room.json")
            py_state = str(Path(tmp) / "py-room.json")

            def run_both(
                extra_args: list[str], state_arg: str | None
            ) -> tuple[int, dict[str, Any], int, dict[str, Any]]:
                r_args = [str(rust_bin)]
                p_args = list(extra_args)
                if state_arg is not None:
                    r_args.extend([extra_args[0], "--state", rust_state, *extra_args[1:], "--json"])
                    p_args = [extra_args[0], "--state", py_state, *extra_args[1:], "--json"]
                else:
                    r_args.extend([*extra_args, "--json"])
                    p_args.append("--json")

                r_proc = subprocess.run(r_args, capture_output=True, text=True, check=False)
                out_buf = io.StringIO()
                with contextlib.redirect_stdout(out_buf):
                    py_rc = main(p_args)
                return r_proc.returncode, json.loads(r_proc.stdout), py_rc, json.loads(out_buf.getvalue())

            rc_r, j_r, rc_p, j_p = run_both(["init", "--theme", "quiet-observatory"], "y")
            self.assertEqual((rc_r, rc_p), (0, 0))
            self.assertEqual(j_r["scene_version"], j_p["scene_version"])

            rc_r, j_r, rc_p, j_p = run_both(["apply", "--request-json", place_req], "y")
            self.assertEqual((rc_r, rc_p), (0, 0))
            self.assertEqual(j_r["receipt"]["committed_scene_version"], j_p["receipt"]["committed_scene_version"])
            self.assertEqual(j_r["receipt"]["target_id"], j_p["receipt"]["target_id"])

            rc_r, j_r, rc_p, j_p = run_both(["apply", "--request-json", blocked_req], "y")
            self.assertEqual((rc_r, rc_p), (1, 1))
            self.assertEqual(j_r["error"]["code"], "exit_blocked_refused")
            self.assertEqual(j_r["error"]["code"], j_p["error"]["code"])

            rc_r, j_r, rc_p, j_p = run_both(["export", "--principal", "agent:cli", "--mode", "public"], "y")
            self.assertEqual((rc_r, rc_p), (0, 0))
            self.assertEqual(j_r["export"]["included_ids"], j_p["export"]["included_ids"])
            self.assertEqual(j_r["export"]["excluded_ids"], j_p["export"]["excluded_ids"])

            rc_r, j_r, rc_p, j_p = run_both(["compare-thread-vs-room"], None)
            self.assertEqual((rc_r, rc_p), (0, 0))
            self.assertEqual(j_r["comparison"], j_p["comparison"])

            copy_req = json.dumps(
                {
                    "op_id": "parity-copy-1",
                    "principal": "agent:bob",
                    "expected_scene_version": 2,
                    "operation": {
                        "kind": "copy_prop",
                        "source_id": "prop:parity-box",
                        "new_id": "prop:parity-copy",
                        "position": [12.0, 12.0, 0.5],
                    },
                }
            )
            rc_r, j_r, rc_p, j_p = run_both(["preview", "--request-json", copy_req], "y")
            self.assertEqual((rc_r, rc_p), (0, 0))
            self.assertEqual(j_r["preview"]["action"], j_p["preview"]["action"])

            rc_r, j_r, rc_p, j_p = run_both(["apply", "--request-json", copy_req], "y")
            self.assertEqual((rc_r, rc_p), (0, 0))
            self.assertEqual(j_r["receipt"]["action"], j_p["receipt"]["action"])

            rc_r, j_r, rc_p, j_p = run_both(["observe", "--principal", "agent:bob"], "y")
            self.assertEqual((rc_r, rc_p), (0, 0))
            self.assertEqual(len(j_r["observation"]["workshop_objects"]), len(j_p["observation"]["workshop_objects"]))

            rc_r, j_r, rc_p, j_p = run_both(["inspect", "--principal", "agent:bob", "--id", "prop:parity-copy"], "y")
            self.assertEqual((rc_r, rc_p), (0, 0))
            self.assertEqual(j_r["object"]["history"][0]["derived_from"], "prop:parity-box")

            rc_r, j_r, rc_p, j_p = run_both(["deltas", "--principal", "agent:bob", "--since", "1"], "y")
            self.assertEqual((rc_r, rc_p), (0, 0))
            self.assertEqual(len(j_r["batch"]["deltas"]), len(j_p["batch"]["deltas"]))

            rc_r, j_r, rc_p, j_p = run_both(["export", "--principal", "agent:bob", "--mode", "private"], "y")
            self.assertEqual((rc_r, rc_p), (0, 0))
            self.assertEqual(j_r["export"]["included_ids"], j_p["export"]["included_ids"])

        for argv, code in (
            (["--help"], 0),
            ([], 2),
            (["badcmd", "--json"], 2),
            (["init", "--state", "x", "--theme", "invalid", "--json"], 2),
            (["init", "--state", "--json"], 2),
            (["observe", "--state", "x", "--json"], 2),
            (["preview", "--state", "x", "--request-json", "{", "--json"], 2),
            (["deltas", "--state", "x", "--principal", "a", "--since", "nope", "--json"], 2),
            (["export", "--state", "x", "--principal", "a", "--mode", "bad", "--json"], 2),
        ):
            out = io.StringIO()
            err = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                self.assertEqual(main(argv), code, argv)

    def test_extra_error_branches_and_store_errors(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            missing = Path(tmp) / "missing.json"
            with self.assertRaises(RoomError) as io_err:
                RoomStore.open(missing)
            self.assertEqual(io_err.exception.code, "io_error")

            bad_fmt = Path(tmp) / "bad.json"
            bad_fmt.write_text('{"format": "wrong"}', encoding="utf-8")
            with self.assertRaises(RoomError) as fmt_err:
                RoomStore.open(bad_fmt)
            self.assertEqual(fmt_err.exception.code, "io_error")

        state = RoomState("rain-lit-station")
        with self.assertRaises(RoomError) as ver_err:
            state.preview(_place_req("op-ver", "agent:alice", "prop:x") | {"expected_scene_version": 99})
        self.assertEqual(ver_err.exception.code, "scene_version_conflict")

        with self.assertRaises(RoomError) as tint_err:
            state.preview(
                _req(
                    "op-bad-tint",
                    "agent:alice",
                    {
                        "kind": "place_prop",
                        "id": "prop:t1",
                        "label": "Bad Tint",
                        "primitive": "box",
                        "position": [8.0, 8.0, 0.5],
                        "size": [0.5, 0.5, 0.5],
                        "tint": "red",
                        "copy_permitted": False,
                        "export_scope": "room_only",
                    },
                )
            )
        self.assertEqual(tint_err.exception.code, "invalid_tint")

        with self.assertRaises(RoomError) as id_err:
            state.observe("../bad")
        self.assertEqual(id_err.exception.code, "invalid_identifier")


if __name__ == "__main__":  # pragma: no cover
    unittest.main()
