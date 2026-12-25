"""Consumer release verification and test-only key-rotation rehearsal (#499).

Exercises agentciv-archive verification commands (`verify-release-keys`,
`verify-file-seal-set`, `decide-release-trust`, `seal-file`, `keygen`) on
unpublished synthetic release candidates without creating production keys,
modifying repo release files, or executing unverified candidate artifacts.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile

_ROW_RE = re.compile(r"^([0-9a-f]{64})  ([A-Za-z0-9_.-]+)$")
_SEMVER_RE = re.compile(r"^v([0-9]+)\.([0-9]+)\.([0-9]+)$")


class ReleaseRehearsalError(RuntimeError):
    """Raised when synthetic rehearsal artifact creation or invocation fails."""


@dataclass(frozen=True)
class ConsumerPolicy:
    """Independently trusted consumer policy for verifying a candidate release."""

    expected_repo: str
    expected_workflow: str
    expected_ref: str
    min_version: str
    expected_version: str | None
    target_asset: str
    pinned_keyset_path: Path
    pinned_keyset_sha256: str
    require_publisher_seals: bool = True
    require_build_provenance: bool = True
    previous_keyset_path: Path | None = None
    trusted_time: str | None = None


def parse_semver(version: str) -> tuple[int, int, int]:
    match = _SEMVER_RE.fullmatch(version.strip())
    if match is None:
        raise ValueError(f"Invalid semantic version tag: {version!r}")
    return int(match.group(1)), int(match.group(2)), int(match.group(3))


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def find_or_build_archive_binary(repo_root: Path) -> Path:
    """Compile agentciv-archive with pq-seal via Cargo and return its exact executable path."""
    proc = subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "-p",
            "agentciv-archive",
            "--features",
            "pq-seal",
            "--message-format=json",
        ],
        cwd=repo_root,
        capture_output=True,
        text=True,
        timeout=180,
        check=True,
    )
    exe_path: Path | None = None
    for line in proc.stdout.splitlines():
        if not line.strip():
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if (
            isinstance(msg, dict)
            and msg.get("reason") == "compiler-artifact"
            and isinstance(msg.get("target"), dict)
            and msg["target"].get("name") == "agentciv-archive"
            and isinstance(msg.get("executable"), str)
        ):
            exe_path = Path(msg["executable"])
    if exe_path is None or not exe_path.is_file():
        raise ReleaseRehearsalError("Could not locate compiled agentciv-archive binary")
    return exe_path


def verify_candidate_release(
    candidate_dir: Path,
    policy: ConsumerPolicy,
    *,
    archive_bin: Path,
    provenance_bundle_path: Path | None = None,
) -> dict[str, object]:
    """Verify byte integrity, build provenance, and publisher approval separately."""
    refusals: list[str] = []

    # 1. Byte integrity + rollback check (never executes candidate binaries).
    manifest_path = candidate_dir / "SHA256SUMS"
    version_path = candidate_dir / "VERSION"
    commit_path = candidate_dir / "SOURCE_COMMIT"
    byte_verdict: dict[str, object] = {
        "status": "fail",
        "executed_candidate": False,
        "reasons": [],
    }
    byte_reasons: list[str] = []

    manifest_sha256: str | None = None
    observed_version: str | None = None
    observed_commit: str | None = None
    digests: dict[str, str] = {}

    if not manifest_path.is_file():
        byte_reasons.append("missing_manifest")
    else:
        manifest_sha256 = sha256_file(manifest_path)
        for line in manifest_path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            m = _ROW_RE.fullmatch(line)
            if m is None:
                byte_reasons.append("malformed_manifest_row")
                continue
            digests[m.group(2)] = m.group(1)

        for required_name in ("VERSION", "SOURCE_COMMIT", policy.target_asset):
            if required_name not in digests:
                byte_reasons.append(f"missing_in_manifest:{required_name}")

        for asset_name, expected_hex in sorted(digests.items()):
            asset_file = candidate_dir / asset_name
            if not asset_file.is_file():
                byte_reasons.append(f"missing_asset_file:{asset_name}")
            elif sha256_file(asset_file) != expected_hex:
                byte_reasons.append(f"digest_mismatch:{asset_name}")

    if version_path.is_file():
        observed_version = version_path.read_text(encoding="utf-8").strip()
        try:
            obs_sv = parse_semver(observed_version)
            min_sv = parse_semver(policy.min_version)
            if obs_sv < min_sv:
                byte_reasons.append("rollback_rejected")
        except ValueError:
            byte_reasons.append("invalid_version_format")
        if policy.expected_version is not None and observed_version != policy.expected_version:
            byte_reasons.append("wrong_version")
    else:
        byte_reasons.append("missing_version_file")

    if commit_path.is_file():
        observed_commit = commit_path.read_text(encoding="utf-8").strip()
    else:
        byte_reasons.append("missing_source_commit")

    if not byte_reasons:
        byte_verdict["status"] = "pass"
    else:
        refusals.extend(byte_reasons)
    byte_verdict["reasons"] = byte_reasons
    byte_verdict["version"] = observed_version
    byte_verdict["source_commit"] = observed_commit
    byte_verdict["manifest_sha256"] = manifest_sha256

    # 2. Build provenance verdict (separate from publisher approval).
    prov_verdict: dict[str, object]
    if provenance_bundle_path is None:
        prov_verdict = {
            "status": "unavailable_offline",
            "reasons": ["no_supplied_provenance_material"],
        }
        if policy.require_build_provenance:
            refusals.append("provenance_unavailable_offline")
    else:
        prov_reasons: list[str] = []
        try:
            prov = json.loads(provenance_bundle_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            prov = None
            prov_reasons.append("unreadable_provenance_bundle")

        if isinstance(prov, dict):
            if prov.get("subject_name") != "SHA256SUMS":
                prov_reasons.append("provenance_subject_mismatch")
            if manifest_sha256 is None or prov.get("subject_sha256") != manifest_sha256:
                prov_reasons.append("provenance_digest_mismatch")
            if prov.get("repo") != policy.expected_repo:
                prov_reasons.append("provenance_repo_mismatch")
            if prov.get("signer_workflow") != policy.expected_workflow:
                prov_reasons.append("provenance_workflow_mismatch")
            if prov.get("source_ref") != policy.expected_ref:
                prov_reasons.append("provenance_ref_mismatch")
            if observed_commit is None or prov.get("source_commit") != observed_commit:
                prov_reasons.append("provenance_commit_mismatch")
        elif not prov_reasons:
            prov_reasons.append("invalid_provenance_object")

        if not prov_reasons:
            prov_verdict = {"status": "pass", "reasons": []}
        else:
            prov_verdict = {"status": "fail", "reasons": prov_reasons}
            refusals.extend(prov_reasons)

    # 3. Publisher approval verdict (pinned keyset + key transitions + dual file seals).
    pub_reasons: list[str] = []
    pub_verdict: dict[str, object] = {
        "status": "fail",
        "keyset_verified": False,
        "seals_verified": False,
        "reasons": [],
    }
    if not policy.pinned_keyset_path.is_file():
        pub_reasons.append("missing_pinned_keyset")
    elif sha256_file(policy.pinned_keyset_path) != policy.pinned_keyset_sha256:
        pub_reasons.append("pinned_keyset_digest_mismatch")
    else:
        keyset_obj = json.loads(policy.pinned_keyset_path.read_text(encoding="utf-8"))
        active_keys = [
            k for k in keyset_obj.get("keys", []) if isinstance(k, dict) and k.get("status") == "active"
        ]
        if policy.require_publisher_seals and not active_keys:
            pub_reasons.append("no_active_release_keys")

        # Validate keyset statements and succession transitions using real archive binary.
        vk_proc = subprocess.run(
            [str(archive_bin), "verify-release-keys", str(policy.pinned_keyset_path.parent)],
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        if vk_proc.returncode != 0:
            pub_reasons.append(f"verify_release_keys_failed:{vk_proc.stdout.strip() or vk_proc.stderr.strip()}")
        else:
            pub_verdict["keyset_verified"] = True

        seal_paths = sorted(candidate_dir.glob("SHA256SUMS.*.seal.json"))
        if policy.require_publisher_seals and manifest_path.is_file():
            if not seal_paths:
                pub_reasons.append("missing_seal_files")
            else:
                seal_cmd = [
                    str(archive_bin),
                    "verify-file-seal-set",
                    str(manifest_path),
                    "--keys",
                    str(policy.pinned_keyset_path),
                ]
                for sp in seal_paths:
                    seal_cmd.extend(["--member", str(sp)])
                seal_proc = subprocess.run(
                    seal_cmd,
                    capture_output=True,
                    text=True,
                    timeout=30,
                    check=False,
                )
                if seal_proc.returncode != 0:
                    pub_reasons.append(
                        f"verify_file_seal_set_failed:{seal_proc.stdout.strip() or seal_proc.stderr.strip()}"
                    )
                else:
                    pub_verdict["seals_verified"] = True

                trust_cmd = [
                    str(archive_bin),
                    "decide-release-trust",
                    str(manifest_path),
                    "--key-dir",
                    str(policy.pinned_keyset_path.parent),
                ]
                if policy.trusted_time is not None:
                    trust_cmd.extend(["--trusted-time", policy.trusted_time])
                if policy.previous_keyset_path is not None:
                    trust_cmd.extend(["--previous-keys", str(policy.previous_keyset_path)])
                for sp in seal_paths:
                    trust_cmd.extend(["--member", str(sp)])
                trust_proc = subprocess.run(
                    trust_cmd,
                    capture_output=True,
                    text=True,
                    timeout=30,
                    check=False,
                )
                if trust_proc.returncode != 0:
                    pub_reasons.append(
                        f"decide_release_trust_failed:{trust_proc.stdout.strip() or trust_proc.stderr.strip()}"
                    )

    if not pub_reasons:
        pub_verdict["status"] = "pass"
    else:
        refusals.extend(pub_reasons)
    pub_verdict["reasons"] = pub_reasons

    return {
        "install_permitted": len(refusals) == 0,
        "refusal_reasons": refusals,
        "verdicts": {
            "byte_integrity": byte_verdict,
            "build_provenance": prov_verdict,
            "publisher_approval": pub_verdict,
        },
    }


def _run_keygen(archive_bin: Path, alg: str, out_key_path: Path) -> dict[str, object]:
    proc = subprocess.run(
        [str(archive_bin), "keygen", "--alg", alg, "--out", str(out_key_path)],
        capture_output=True,
        text=True,
        timeout=30,
        check=True,
    )
    pub = json.loads(proc.stdout)
    assert isinstance(pub, dict)
    return pub


def _seal_file(
    archive_bin: Path,
    target_file: Path,
    key_file: Path,
    out_seal: Path,
    *,
    purpose: str,
    sealed_at: str,
) -> None:
    subprocess.run(
        [
            str(archive_bin),
            "seal-file",
            str(target_file),
            str(key_file),
            "--purpose",
            purpose,
            "--sealed-at",
            sealed_at,
            "--out",
            str(out_seal),
        ],
        capture_output=True,
        text=True,
        timeout=30,
        check=True,
    )


def build_synthetic_candidate(
    archive_bin: Path,
    out_dir: Path,
    *,
    version: str,
    commit: str,
    asset_name: str,
    asset_bytes: bytes,
    signing_keys: list[tuple[str, Path]],
    sealed_at: str,
    workflow: str = ".github/workflows/release.yml",
) -> Path:
    """Create an unpublished synthetic release directory with SHA256SUMS, seals, and provenance."""
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "VERSION").write_bytes((version + "\n").encode("utf-8"))
    (out_dir / "SOURCE_COMMIT").write_bytes((commit + "\n").encode("utf-8"))
    (out_dir / asset_name).write_bytes(asset_bytes)

    rows = []
    for fname in ("SOURCE_COMMIT", "VERSION", asset_name):
        digest = sha256_file(out_dir / fname)
        rows.append(f"{digest}  {fname}")
    manifest_path = out_dir / "SHA256SUMS"
    manifest_path.write_bytes(("\n".join(rows) + "\n").encode("utf-8"))

    for key_id, key_file in signing_keys:
        seal_path = out_dir / f"SHA256SUMS.{key_id}.seal.json"
        _seal_file(
            archive_bin,
            manifest_path,
            key_file,
            seal_path,
            purpose="agentciv-release-manifest",
            sealed_at=sealed_at,
        )

    prov_path = out_dir / "provenance.json"
    prov_path.write_text(
        json.dumps(
            {
                "subject_name": "SHA256SUMS",
                "subject_sha256": sha256_file(manifest_path),
                "repo": "blisspixel/AgentCiv",
                "signer_workflow": workflow,
                "source_ref": "refs/heads/main",
                "source_commit": commit,
            },
            indent=2,
        ),
        encoding="utf-8",
    )
    return prov_path


def run_synthetic_rehearsal(archive_bin: Path) -> dict[str, object]:
    """Execute full #499 consumer verification + key-rotation rehearsal in temp dir."""
    with tempfile.TemporaryDirectory(prefix="agentciv-rel-rehearsal-") as tmp:
        root = Path(tmp)
        priv_dir = root / "private_keys"
        priv_dir.mkdir()
        k1_priv = priv_dir / "k1.key.json"
        k2_priv = priv_dir / "k2.key.json"
        k3_priv = priv_dir / "k3.key.json"

        k1_pub = _run_keygen(archive_bin, "ed25519+ml-dsa-65", k1_priv)
        k2_pub = _run_keygen(archive_bin, "slh-dsa-sha2-128s", k2_priv)
        k3_pub = _run_keygen(archive_bin, "ed25519+ml-dsa-65", k3_priv)

        # Genesis keyset dir.
        ks1_dir = root / "keyset_v1"
        ks1_dir.mkdir()
        ks1_file = ks1_dir / "keyset.json"
        ks1_obj = {
            "keyset_version": "agentciv-release-keys/0.1-draft",
            "state": "keys_published",
            "keys": [
                {
                    "name": "release-hybrid",
                    "alg": k1_pub["alg"],
                    "key_id": k1_pub["key_id"],
                    "pubkey_b64": k1_pub["pubkey_b64"],
                    "not_before": "2026-12-01T00:00:00Z",
                    "status": "active",
                    "introduced_by": "genesis",
                },
                {
                    "name": "release-slh-dsa",
                    "alg": k2_pub["alg"],
                    "key_id": k2_pub["key_id"],
                    "pubkey_b64": k2_pub["pubkey_b64"],
                    "not_before": "2026-12-01T00:00:00Z",
                    "status": "active",
                    "introduced_by": "genesis",
                },
            ],
        }
        ks1_file.write_text(json.dumps(ks1_obj, indent=2), encoding="utf-8")

        c1_dir = root / "cand_v0_9_0"
        c1_prov = build_synthetic_candidate(
            archive_bin,
            c1_dir,
            version="v0.9.0",
            commit="1111111111111111111111111111111111111111",
            asset_name="agentciv-v0.9.0-linux-x86_64.tar.gz",
            asset_bytes=b"synthetic release archive bytes 0.9.0\n",
            signing_keys=[(str(k1_pub["key_id"]), k1_priv), (str(k2_pub["key_id"]), k2_priv)],
            sealed_at="2026-12-10T00:00:00Z",
        )
        policy1 = ConsumerPolicy(
            expected_repo="blisspixel/AgentCiv",
            expected_workflow=".github/workflows/release.yml",
            expected_ref="refs/heads/main",
            min_version="v0.9.0",
            expected_version="v0.9.0",
            target_asset="agentciv-v0.9.0-linux-x86_64.tar.gz",
            pinned_keyset_path=ks1_file,
            pinned_keyset_sha256=sha256_file(ks1_file),
            trusted_time="2026-12-20T00:00:00Z",
        )
        v1_res = verify_candidate_release(c1_dir, policy1, archive_bin=archive_bin, provenance_bundle_path=c1_prov)

        # Rotate keyset: add k3 + retire k1 cleanly using agentciv-archive seal-file.
        ks2_dir = root / "keyset_v2"
        transitions = ks2_dir / "transitions"
        transitions.mkdir(parents=True)
        add_stmt = transitions / "0001-add-hybrid-next.json"
        add_stmt.write_text(
            json.dumps(
                {
                    "statement_version": "agentciv-release-key-statement/0.1-draft",
                    "action": "add",
                    "key": {
                        "name": "release-hybrid-next",
                        "alg": k3_pub["alg"],
                        "key_id": k3_pub["key_id"],
                        "pubkey_b64": k3_pub["pubkey_b64"],
                        "not_before": "2026-12-15T00:00:00Z",
                    },
                    "created_at": "2026-12-15T00:00:00Z",
                },
                indent=2,
            ),
            encoding="utf-8",
        )
        for signer_id, signer_priv in (
            (str(k3_pub["key_id"]), k3_priv),
            (str(k1_pub["key_id"]), k1_priv),
            (str(k2_pub["key_id"]), k2_priv),
        ):
            _seal_file(
                archive_bin,
                add_stmt,
                signer_priv,
                transitions / f"0001-add-hybrid-next.{signer_id}.seal.json",
                purpose="agentciv-release-key-statement",
                sealed_at="2026-12-15T01:00:00Z",
            )

        retire_stmt = transitions / "0002-retire-hybrid.json"
        retire_stmt.write_text(
            json.dumps(
                {
                    "statement_version": "agentciv-release-key-statement/0.1-draft",
                    "action": "retire",
                    "key": {"alg": k1_pub["alg"], "key_id": k1_pub["key_id"]},
                    "created_at": "2026-12-16T00:00:00Z",
                },
                indent=2,
            ),
            encoding="utf-8",
        )
        for signer_id, signer_priv in (
            (str(k1_pub["key_id"]), k1_priv),
            (str(k2_pub["key_id"]), k2_priv),
        ):
            _seal_file(
                archive_bin,
                retire_stmt,
                signer_priv,
                transitions / f"0002-retire-hybrid.{signer_id}.seal.json",
                purpose="agentciv-release-key-statement",
                sealed_at="2026-12-16T01:00:00Z",
            )

        ks2_file = ks2_dir / "keyset.json"
        ks2_obj = {
            "keyset_version": "agentciv-release-keys/0.1-draft",
            "state": "keys_published",
            "keys": [
                {
                    "name": "release-hybrid",
                    "alg": k1_pub["alg"],
                    "key_id": k1_pub["key_id"],
                    "pubkey_b64": k1_pub["pubkey_b64"],
                    "not_before": "2026-12-01T00:00:00Z",
                    "status": "retired",
                    "introduced_by": "genesis",
                    "status_changed_at": "2026-12-16T00:00:00Z",
                    "retirement": "transitions/0002-retire-hybrid.json",
                },
                {
                    "name": "release-slh-dsa",
                    "alg": k2_pub["alg"],
                    "key_id": k2_pub["key_id"],
                    "pubkey_b64": k2_pub["pubkey_b64"],
                    "not_before": "2026-12-01T00:00:00Z",
                    "status": "active",
                    "introduced_by": "genesis",
                },
                {
                    "name": "release-hybrid-next",
                    "alg": k3_pub["alg"],
                    "key_id": k3_pub["key_id"],
                    "pubkey_b64": k3_pub["pubkey_b64"],
                    "not_before": "2026-12-15T00:00:00Z",
                    "status": "active",
                    "introduced_by": "transitions/0001-add-hybrid-next.json",
                },
            ],
        }
        ks2_file.write_text(json.dumps(ks2_obj, indent=2), encoding="utf-8")

        c2_dir = root / "cand_v0_9_1"
        c2_prov = build_synthetic_candidate(
            archive_bin,
            c2_dir,
            version="v0.9.1",
            commit="2222222222222222222222222222222222222222",
            asset_name="agentciv-v0.9.1-linux-x86_64.tar.gz",
            asset_bytes=b"synthetic release archive bytes 0.9.1\n",
            signing_keys=[(str(k3_pub["key_id"]), k3_priv), (str(k2_pub["key_id"]), k2_priv)],
            sealed_at="2026-12-18T00:00:00Z",
        )
        policy2 = ConsumerPolicy(
            expected_repo="blisspixel/AgentCiv",
            expected_workflow=".github/workflows/release.yml",
            expected_ref="refs/heads/main",
            min_version="v0.9.1",
            expected_version="v0.9.1",
            target_asset="agentciv-v0.9.1-linux-x86_64.tar.gz",
            pinned_keyset_path=ks2_file,
            pinned_keyset_sha256=sha256_file(ks2_file),
            previous_keyset_path=ks1_file,
            trusted_time="2026-12-20T00:00:00Z",
        )
        v2_res = verify_candidate_release(c2_dir, policy2, archive_bin=archive_bin, provenance_bundle_path=c2_prov)
        return {"pre_rotation": v1_res, "post_rotation": v2_res}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run #499 consumer release verification rehearsal.")
    parser.add_argument("--self-rehearsal", action="store_true", help="Run test-only dual-seal & key-rotation rehearsal.")
    parser.add_argument("--archive-bin", type=Path, help="Optional path to agentciv-archive built with pq-seal.")
    args = parser.parse_args(argv)
    if args.self_rehearsal:
        repo_root = Path(__file__).resolve().parents[2]
        archive_bin = args.archive_bin or find_or_build_archive_binary(repo_root)
        print(json.dumps(run_synthetic_rehearsal(archive_bin), indent=2, sort_keys=True))
        return 0
    parser.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
