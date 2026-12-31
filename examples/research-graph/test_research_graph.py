"""Parity tests verifying agentciv-directory research graph builds and fault rejections."""
from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import research_graph as rg

REPO = Path(__file__).resolve().parents[2]


class ResearchGraphParityTests(unittest.TestCase):
    built_dir: tempfile.TemporaryDirectory[str]
    graph_path: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.built_dir = tempfile.TemporaryDirectory()
        out = Path(cls.built_dir.name) / "site"
        proc = subprocess.run(
            ["cargo", "run", "--locked", "-p", "agentciv-directory", "--", "build", "--output", str(out)],
            cwd=REPO,
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode != 0:
            raise RuntimeError(f"agentciv-directory build failed:\n{proc.stdout}\n{proc.stderr}")
        cls.graph_path = out / "research-graph.json"

    @classmethod
    def tearDownClass(cls) -> None:
        cls.built_dir.cleanup()

    def test_landscape_denominators_pins_and_multiple_versions(self) -> None:
        graph = rg.load_graph(self.graph_path)
        path = self.graph_path.with_name("research-sources.json")
        sources = rg.load_graph(path)
        with redirect_stdout(StringIO()) as output:
            self.assertEqual(rg.main(["landscape", "--graph", str(self.graph_path),
                                      "--sources", str(path), "--json"]), 0)
        landscape = json.loads(output.getvalue())
        self.assertEqual(landscape, rg.collect_landscape(graph, sources))
        groups = landscape["groups"]
        self.assertEqual(groups["node_kind"]["source"]["count"], 5)
        self.assertEqual(groups["source_review"]["cited"]["count"], 4)
        self.assertEqual(groups["source_review"]["checked"]["count"], 1)
        self.assertEqual(groups["execution_state"]["offline_step_built"]["count"], 9)
        self.assertEqual(groups["execution_state"]["observed_local_pilot"]["count"], 2)
        self.assertEqual(groups["authorization_state"]["offline_no_participants"]["count"], 10)
        self.assertEqual(groups["authorization_state"]["owner_authorized_completed"]["count"], 1)
        self.assertEqual(groups["artifact_kind"]["runnable_code"]["count"], 10)
        self.assertEqual(groups["artifact_kind"]["documentation_or_record"]["count"], 33)
        studies = rg.load_graph(path.with_name("research-studies.json"))["studies"]
        for axis in ("execution_state", "authorization_state"):
            expected = {s[axis] for s in studies}
            self.assertEqual(set(groups[axis]), expected)
            for label in expected:
                members = sorted(s["id"] for s in studies if s[axis] == label)
                self.assertEqual(groups[axis][label]["ids"], members)
        self.assertEqual(len(landscape["arxiv_families"]), 4)
        self.assertIn("unspecified", landscape["arxiv_families"]["2411.00986"])
        self.assertIn("NIST AI 100-1", groups["unresolved_work_identifiers"])
        for rows in groups.values():
            for row in rows.values():
                self.assertEqual(row["count"], len(set(row["ids"])))
                self.assertEqual(row["ids"], sorted(row["ids"]))

        # Simulate two notes on different versions of a work and a third on the same version.
        entries = sources["sources"]
        entries[0]["identifier"] = "arXiv:2509.07961v1"
        entries[1]["identifier"] = "arXiv:2509.07961v2"
        entries[2]["identifier"] = "arXiv:2509.07961v2"
        result = rg.collect_landscape(graph, sources)
        self.assertNotEqual(landscape["sources_json_sha256"], result["sources_json_sha256"])
        self.assertEqual(landscape["graph_json_sha256"], result["graph_json_sha256"])
        family = result["arxiv_families"]["2509.07961"]
        self.assertEqual(len(family["v2"]), 2)
        self.assertEqual(len(family["v1"]), 1)
        self.assertEqual(len(result["arxiv_families"]), 2)
        self.assertEqual(result["groups"]["node_kind"]["source"]["count"], 5)

    def test_public_scope_before_counts_or_diagnostics(self) -> None:
        sources = rg.load_graph(self.graph_path.with_name("research-sources.json"))
        studies = rg.load_graph(self.graph_path.with_name("research-studies.json"))
        for kind in sorted(rg.VALID_NODE_KINDS):
            for field, bad in [("publication_scope", "private"), ("publication_scope", None),
                               ("editorial_status", "withdrawn"), ("editorial_status", None)]:
                with self.subTest(kind=kind, field=field, bad=bad):
                    graph = rg.load_graph(self.graph_path)
                    node = next(n for n in graph["nodes"] if n["node_kind"] == kind)
                    node[field] = bad
                    with self.assertRaisesRegex(rg.GraphVerificationError, "outside public") as err:
                        rg.verify_graph(graph)
                    self.assertNotIn(node["id"], str(err.exception))
                    with self.assertRaisesRegex(rg.GraphVerificationError, "outside public") as err:
                        rg.collect_landscape(graph, sources, studies)
                    self.assertNotIn(node["id"], str(err.exception))
        graph = rg.load_graph(self.graph_path)
        study = next(n for n in graph["nodes"] if n["node_kind"] == "study")
        study["publication_scope"] = "repository_only"
        with self.assertRaisesRegex(rg.GraphVerificationError, "outside public"):
            rg.verify_graph(graph)

    def test_compare_studies_before_reporting_outcomes(self) -> None:
        graph = rg.load_graph(self.graph_path)
        sources_path = self.graph_path.with_name("research-sources.json")
        studies_path = self.graph_path.with_name("research-studies.json")
        sources = rg.load_graph(sources_path)
        studies = rg.load_graph(studies_path)
        self.assertFalse(rg.collect_landscape(graph, sources)["study_catalog_checked"])
        command = ["landscape", "--graph", str(self.graph_path), "--json",
                   "--sources", str(sources_path), "--studies"]
        with redirect_stdout(StringIO()) as output:
            self.assertEqual(rg.main([*command, str(studies_path)]), 0)
        result = json.loads(output.getvalue())
        self.assertTrue(result["study_catalog_checked"])
        self.assertEqual(len(result["studies_json_sha256"]), 64)
        rows = studies["studies"]
        for bad in (rows[:-1], rows + rows[:1], [None], [dict(rows[0], id="unknown")],
                    [dict(rows[0], observed_or_expected_outcome="positive")] + rows[1:],
                    [dict(rows[0], case_count_note="different sample")] + rows[1:]):
            with self.assertRaises(rg.GraphVerificationError):
                rg.collect_landscape(graph, sources, dict(studies, studies=bad))
        with redirect_stdout(StringIO()) as output:
            self.assertEqual(rg.main([*command, str(sources_path)]), 1)
        self.assertEqual(list(json.loads(output.getvalue())), ["error"])
        for field in ("authorization_state", "execution_state", "evidence_state"):
            changed = rg.load_graph(self.graph_path)
            next(n for n in changed["nodes"] if n["node_kind"] == "study")[field] = "unknown"
            with self.assertRaises(rg.GraphVerificationError):
                rg.collect_landscape(changed, sources)
        for inference in (True, None):
            bad_entry = dict(rows[0], uses_model_inference=inference, disclosure_required=False)
            with self.assertRaises(rg.GraphVerificationError):
                rg.collect_landscape(graph, sources, dict(studies, studies=[bad_entry] + rows[1:]))
        changed = rg.load_graph(self.graph_path)
        study = next(n for n in changed["nodes"] if n["id"] == rows[0]["id"])
        del study["evidence_state"]
        with self.assertRaises(rg.GraphVerificationError):
            rg.collect_landscape(changed, sources, studies)
        states = {"execution_state": "observed_local_pilot", "authorization_state": "unauthorized_proposal"}
        study.update(states, evidence_state=states["execution_state"])
        with self.assertRaisesRegex(rg.GraphVerificationError, "unauthorized proposal"):
            rg.collect_landscape(changed, sources, dict(studies, studies=[dict(rows[0], **states)] + rows[1:]))
        for count in (True, 999):
            with self.assertRaisesRegex(rg.GraphVerificationError, "study count"):
                rg.verify_graph(dict(graph, counts=dict(graph["counts"], studies=count)))

    def test_historical_study_and_artifact_counts_remain_reproducible(self) -> None:
        # Only study and artifact dimensions from the published 0553558 graph.
        # There are no source notes in this projection.
        old = rg.load_graph(Path(__file__).with_name("study-counts-0553558.json"))
        groups = rg.collect_landscape(old, {"schema_version": 1, "sources": []})["groups"]
        self.assertEqual(groups["execution_state"]["proposed"]["count"], 6)
        self.assertEqual(groups["execution_state"]["offline_step_built"]["count"], 3)
        self.assertEqual(groups["execution_state"]["observed_local_pilot"]["count"], 2)
        self.assertEqual(groups["authorization_state"]["unauthorized_proposal"]["count"], 6)
        self.assertEqual(groups["artifact_kind"]["runnable_code"]["count"], 4)
        self.assertEqual(groups["artifact_kind"]["documentation_or_record"]["count"], 27)
        current = rg.load_graph(self.graph_path)
        nodes = {node["id"]: node for node in current["nodes"]}
        for key in groups["execution_state"]["proposed"]["ids"]:
            self.assertEqual(nodes[key]["execution_state"], "offline_step_built")
            self.assertEqual(nodes[key]["authorization_state"], "offline_no_participants")

    def test_historical_projection_requires_the_unchanged_record(self) -> None:
        old = rg.load_graph(Path(__file__).with_name("study-counts-0553558.json"))
        old["nodes"][0]["id"] = "unlisted-fixture"
        with self.assertRaisesRegex(rg.GraphVerificationError, "outside public") as err:
            rg.collect_landscape(old, {"schema_version": 1, "sources": []})
        self.assertNotIn("unlisted-fixture", str(err.exception))

    def test_landscape_refuses_mixed_sources_and_unknown_dimensions(self) -> None:
        graph = rg.load_graph(self.graph_path)
        path = self.graph_path.with_name("research-sources.json")
        sources = rg.load_graph(path)
        notes = sources["sources"]
        for bad in ([], [None], notes + notes[:1], [dict(notes[0], id="unknown")],
                    [dict(notes[0], title="changed")], [dict(notes[0], read_depth="full")],
                    [dict(notes[0], review_state="draft-agent")], [dict(notes[0], identifier="")]):
            with self.assertRaises(rg.GraphVerificationError):
                rg.collect_landscape(graph, dict(sources, sources=bad))
        for patch in ({"editorial_status": "draft"}, {"lenses": "unknown"}, {"lenses": ["unknown"]}):
            changed = rg.load_graph(self.graph_path)
            next(node for node in changed["nodes"] if node["node_kind"] == "question").update(patch)
            with self.assertRaises(rg.GraphVerificationError):
                rg.collect_landscape(changed, sources)
        # Passing a graph as the source register must produce a CLI error and no counts.
        with redirect_stdout(StringIO()) as output:
            self.assertEqual(rg.main(["landscape", "--graph", str(self.graph_path),
                                      "--sources", str(self.graph_path), "--json"]), 1)
        self.assertEqual(list(json.loads(output.getvalue())), ["error"])

    def test_verify_lenses_navigation_and_artifact_separation(self) -> None:
        graph = rg.load_graph(self.graph_path)
        summary = rg.verify_graph(graph, REPO / "website" / "research-library.json")
        self.assertTrue(summary["ok"])
        self.assertEqual(summary["counts"]["questions"], 4)
        self.assertEqual(summary["counts"]["dossiers"], 5)
        self.assertEqual(summary["counts"]["sources"], 5)
        self.assertEqual(summary["counts"]["studies"], 11)
        self.assertEqual(summary["counts"]["lenses"], 6)
        self.assertEqual(summary["counts"]["distinct_primary_sources"], 5)

        # CLI verify and lenses commands succeed cleanly.
        self.assertEqual(rg.main(["verify", "--graph", str(self.graph_path), "--json"]), 0)
        self.assertEqual(rg.main(["lenses", "--graph", str(self.graph_path), "--json"]), 0)
        self.assertEqual(rg.main(["gaps", "--graph", str(self.graph_path), "--json"]), 0)

        # Alias resolution maps study:missing-grant-pilot-0.3 -> aciv:study:missing-grant-pilot-0-3.
        study_res = rg.resolve_node_reference(graph, "study:missing-grant-pilot-0.3")
        self.assertEqual(study_res.kind, "exact")
        self.assertEqual(study_res.canonical_id, "aciv:study:missing-grant-pilot-0-3")

        # Ambiguous bare Q08 refuses with exit code 2 without picking one.
        amb_res = rg.resolve_node_reference(graph, "Q08")
        self.assertEqual(amb_res.kind, "ambiguous")
        self.assertEqual(rg.main(["node", "Q08", "--graph", str(self.graph_path), "--json"]), 2)
        self.assertEqual(rg.main(["citation", "Q08", "--graph", str(self.graph_path), "--json"]), 2)

        # Qualified methods IDs now resolve to exact public proposal records.
        for alias, canonical, evidence in (
            ("methods:Q08", "aciv:q:swarm-independent-sources", "synthetic_and_mechanics"),
            ("methods:Q35", "aciv:q:growing-room-connectivity", "none_yet"),
        ):
            resolved = rg.resolve_node_reference(graph, alias)
            self.assertEqual(resolved.kind, "exact")
            self.assertEqual(resolved.canonical_id, canonical)
            node = rg.collect_node_view(graph, canonical)["node"]
            self.assertEqual(node["node_kind"], "question")
            self.assertEqual(node["publication_scope"], "public_site")
            self.assertEqual(node["editorial_status"], "published")
            self.assertEqual(node["execution_state"], "proposed")
            self.assertEqual(node["evidence_state"], evidence)
        self.assertEqual(rg.resolve_node_reference(graph, "working-paper:q08").kind, "not_found")

        # Unknown query returns exit code 1.
        self.assertEqual(rg.main(["node", "aciv:q:missing", "--graph", str(self.graph_path)]), 1)

        # Citation command preserves pinned @edition and NIST source backlinks.
        self.assertEqual(rg.main(["citation", "aciv:q:continuity", "--graph", str(self.graph_path)]), 0)
        nist_cite = rg.collect_citation(graph, "aciv:src:nist-ai-rmf-1-0-core")
        self.assertGreaterEqual(nist_cite["backlink_count"], 1)

    def test_reject_unreviewed_dossiers_before_any_query(self) -> None:
        graph = rg.load_graph(self.graph_path)
        dossier = next(n for n in graph["nodes"] if n["node_kind"] == "dossier")
        with tempfile.TemporaryDirectory() as tmp:
            library = Path(tmp) / "library.json"
            library.write_text('{"schema_version":1,"entries":[]}', encoding="utf-8")
            for command in (
                ["verify"],
                ["node", dossier["id"]],
                ["citation", dossier["id"]],
                ["lenses"],
                ["gaps"],
            ):
                with self.subTest(command=command), redirect_stdout(StringIO()) as out:
                    status = rg.main(
                        [
                            *command,
                            "--graph",
                            str(self.graph_path),
                            "--allowlist",
                            str(library),
                            "--json",
                        ]
                    )
                    self.assertEqual(status, 1)
                    self.assertEqual(
                        json.loads(out.getvalue()),
                        {"error": "dossier not present on allowlist"},
                    )

    def test_dossier_projection_matches_reviewed_fields(self) -> None:
        graph = rg.load_graph(self.graph_path)
        dossier = next(n for n in graph["nodes"] if n["node_kind"] == "dossier")
        with redirect_stdout(StringIO()) as out:
            self.assertEqual(
                rg.main(
                    ["node", dossier["id"], "--graph", str(self.graph_path), "--json"]
                ),
                0,
            )
            self.assertEqual(json.loads(out.getvalue())["node"], dossier)
        original = dossier.copy()
        for key, value in (
            ("node_kind", "question"),
            ("url", "/draft/fictional"),
            ("publication_scope", "private"),
            ("editorial_status", "withdrawn"),
            ("title", "Unreviewed title"),
            ("summary", "Unreviewed summary"),
            ("evidence_state", "Unreviewed evidence"),
            ("private_notes", "synthetic"),
            ("lenses", ["missing"]),
            ("lenses", [dossier["id"]]),
        ):
            with (
                self.subTest(key=key, value=value),
                self.assertRaises(rg.GraphVerificationError),
            ):
                dossier.clear()
                dossier.update(original)
                dossier[key] = value
                rg.verify_graph(graph)

    def test_malformed_review_catalogs_fail_closed(self) -> None:
        library = rg.load_graph(rg.DEFAULT_ALLOWLIST)
        entry = library["entries"][0]
        invalid = [
            '{"schema_version":1,"entries":[],"entries":[]}',
            '{"schema_version":true,"entries":[]}',
            '{"schema_version":1,"entries":null}',
            "[]",
        ]
        for entries in (
            [None],
            [entry, entry],
            [{**entry, "slug": "/unknown"}],
            [{**entry, "summary": ""}],
        ):
            invalid.append(json.dumps({"schema_version": 1, "entries": entries}))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "invalid.json"
            for case, content in enumerate(invalid):
                with self.subTest(case=case), redirect_stdout(StringIO()) as out:
                    path.write_text(content, encoding="utf-8")
                    self.assertEqual(
                        rg.main(
                            [
                                "verify",
                                "--graph",
                                str(self.graph_path),
                                "--allowlist",
                                str(path),
                                "--json",
                            ]
                        ),
                        1,
                    )
                    self.assertIn("error", json.loads(out.getvalue()))

    def test_fault_injection_rejects_draft_agent_and_asymmetric_backlinks(self) -> None:
        graph = rg.load_graph(self.graph_path)
        with tempfile.TemporaryDirectory() as tmp:
            bad1 = json.loads(json.dumps(graph))
            bad1["nodes"][0]["editorial_status"] = "draft-agent"
            p1 = Path(tmp) / "draft.json"
            p1.write_text(json.dumps(bad1), encoding="utf-8")
            self.assertEqual(rg.main(["verify", "--graph", str(p1)]), 1)

            bad2 = json.loads(json.dumps(graph))
            target_id = bad2["edges"][0]["to"]
            bad2["backlinks"][target_id] = []
            p2 = Path(tmp) / "asym.json"
            p2.write_text(json.dumps(bad2), encoding="utf-8")
            self.assertEqual(rg.main(["verify", "--graph", str(p2)]), 1)

            bad3 = json.loads(json.dumps(graph))
            for n in bad3["nodes"]:
                if n["node_kind"] == "artifact":
                    n.pop("artifact_kind", None)
                    break
            p3 = Path(tmp) / "artifact.json"
            p3.write_text(json.dumps(bad3), encoding="utf-8")
            self.assertEqual(rg.main(["verify", "--graph", str(p3)]), 1)


if __name__ == "__main__":
    unittest.main()
