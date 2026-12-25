"""Parity tests verifying agentciv-directory research graph builds and fault rejections."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import research_graph as rg  # noqa: E402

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

    def test_verify_lenses_navigation_and_artifact_separation(self) -> None:
        graph = rg.load_graph(self.graph_path)
        summary = rg.verify_graph(graph, REPO / "website" / "research-library.json")
        self.assertTrue(summary["ok"])
        self.assertEqual(summary["counts"]["questions"], 2)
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

        # Unknown query returns exit code 1.
        self.assertEqual(rg.main(["node", "aciv:q:missing", "--graph", str(self.graph_path)]), 1)

        # Citation command preserves pinned @edition and NIST source backlinks.
        self.assertEqual(rg.main(["citation", "aciv:q:continuity", "--graph", str(self.graph_path)]), 0)
        nist_cite = rg.collect_citation(graph, "aciv:src:nist-ai-rmf-1-0-core")
        self.assertGreaterEqual(nist_cite["backlink_count"], 1)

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
