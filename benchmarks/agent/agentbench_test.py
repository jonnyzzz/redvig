"""Tests of the harness that need no container, no network, and no model."""
import json
import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import agentbench as bench  # noqa: E402

sys.path.insert(0, str(Path(__file__).parent / "images"))
import proxy  # noqa: E402
import export  # noqa: E402

HERE = Path(__file__).parent


class AgentBench(unittest.TestCase):
    def test_website(self):
        """What /benchmarks/ shows is computed from the published runs."""
        results = HERE / "results"
        shown = json.loads((HERE.parent.parent / "website/data/agent_benchmark.json").read_text())
        self.assertEqual(shown, {"series": export.site(sorted(results.glob("[0-9]*.json"), reverse=True)),
                                 "trials": export.trials(results / "trials.json")}, "run export.py site")
        for series in shown["series"]:
            self.assertEqual({t["name"] for t in series["tasks"]}, set(bench.tasks()))

    def test_tasks(self):
        self.assertGreaterEqual(len(bench.tasks()), 12)
        for name, task in bench.tasks().items():
            directory = HERE / "tasks" / name
            self.assertIn(task["repository"], bench.CONFIG["repositories"], name)
            self.assertIn(task["type"], ("list", "edit"), name)
            prompt = (directory / "prompt.md").read_text()
            self.assertNotIn("redvig", prompt.lower(), name)
            if task["type"] == "edit":
                self.assertTrue((directory / "check.sh").exists() and (directory / "solution.sh").exists(), name)
                continue
            truth = (directory / "truth.txt").read_text().splitlines()
            self.assertTrue(truth and truth == sorted(set(truth)), name)
            form = r"[^:]+\.go" if "form `path`," in prompt else r"[^:]+:\d+" if "`path:line`" in prompt else r"[^:]+:\w+"
            for line in truth:
                self.assertRegex(line, f"^{form}$", name)

    def test_score(self):
        task = {"type": "list", "repository": "linux"}
        truth = (HERE / "tasks/linux-sysfs/truth.txt").read_text().splitlines()
        with tempfile.TemporaryDirectory() as d:
            answer = Path(d) / "answer.txt"
            answer.write_text(f"./{truth[0]}\n/work/linux/{truth[1]}\n\n")
            self.assertTrue(bench.score("linux-sysfs", task, Path(d))["solved"])
            answer.write_text(truth[0] + "\nMakefile:1\n")
            got = bench.score("linux-sysfs", task, Path(d))
            self.assertEqual((got["solved"], got["missed"], got["extra"]), (False, 1, 1))

    def test_stalled(self):
        self.assertEqual(bench.stalled([]), 0)
        long = {"start": 100, "end": 350, "usage": {"completion_tokens": 5000}}
        self.assertEqual(bench.stalled([long, {"start": 1, "end": 90, "error": "OSError"}]), 0)
        self.assertEqual(bench.stalled([long, {"start": 0, "end": 30, "usage": {"completion_tokens": 100}}]), 25)

    def test_events(self):
        call = {"id": "c1", "type": "function", "function": {"name": "bash", "arguments": "{}"}}
        message = {"role": "assistant", "content": None, "reasoning_content": "hm", "tool_calls": [call]}
        answer = {"id": "a", "model": "model", "choices": [{"index": 0, "message": message, "finish_reason": "tool_calls"}], "usage": {"completion_tokens": 3}}
        *found, end = proxy.events(answer)
        self.assertEqual(end, b"[DONE]")
        found = [json.loads(e) for e in found]
        deltas = [e["choices"][0]["delta"] for e in found[:-1]]
        self.assertEqual(deltas, [{"role": "assistant", "content": ""}, {"reasoning_content": "hm"}, {"tool_calls": [{"index": 0} | call]}, {}])
        self.assertEqual((found[-2]["choices"][0]["finish_reason"], found[-1]["usage"]), ("tool_calls", {"completion_tokens": 3}))

    def test_order(self):
        plan = list(bench.order(["x", "y", "z"], 5))
        self.assertEqual(plan, list(bench.order(["x", "y", "z"], 5)))
        self.assertEqual(len(set(plan)), 30)
        for n in range(5):
            self.assertEqual({p[0] for p in plan[n * 6:n * 6 + 6]}, {n + 1})

    def test_index_state(self):
        text = "1.0\nup to date   checked in 2 ms\nsymbols      97 of 97 shards, 5 declarations\ndifferences  0 files, read from the disk\n"
        self.assertTrue(bench.index_state(text)["complete"])
        self.assertFalse(bench.index_state(text.replace("97 of", "96 of"))["complete"])
        self.assertFalse(bench.index_state("1.0\nup to date\n")["complete"])

    def test_conditions_differ_only_by_redvig(self):
        a, b = (json.loads((HERE / "images" / n).read_text()) for n in ("kilo.json", "kilo-redvig.json"))
        self.assertEqual(list(b.pop("mcp")), ["redvig"])
        self.assertEqual(a, b)
        self.assertEqual(a["agent"]["code"]["steps"], bench.CONFIG["steps"])

    def test_no_private_address(self):
        private = re.compile(rb"\b(?:192\.168|10\.\d+|172\.(?:1[6-9]|2\d|3[01]))\.\d+\.\d+\b")
        for file in HERE.rglob("*"):
            if file.is_file() and "__pycache__" not in file.parts:
                self.assertIsNone(private.search(file.read_bytes()), file)


unittest.main()
