"""Runs the benchmark on a tiny generated repository, so that it keeps working.

Usage: bench_test.py REDVIG RIPGREP
"""

import json
import sys
import tempfile
import tomllib
import unittest
from statistics import median
from pathlib import Path

sys.dont_write_bytecode = True
import bench

REDVIG, RIPGREP = (str(Path(p).resolve()) for p in sys.argv[1:3])


class BenchTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name).resolve()
        self.repo = self.base / "tiny"
        (self.repo / "src").mkdir(parents=True)
        (self.repo / "README.md").write_text("install, then return\n")
        for i in range(20):
            (self.repo / f"src/f{i}.c").write_text(f"// TODO {i}\nstruct mutex m;\nint f() {{\n  return {i};\n}}\n")
        bench.git("init", "-q", cwd=self.repo)
        bench.git("add", ".", cwd=self.repo)
        bench.git("-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "-m", "t", cwd=self.repo)
        self.commit = bench.git("rev-parse", "HEAD", cwd=self.repo).decode().strip()
        (self.base / "home").mkdir()

    def tools(self, redvig):
        return bench.Tools(redvig, RIPGREP, self.base / "home")

    def test_equal_output_gets_times(self):
        r = bench.measure(self.tools(REDVIG), "tiny", self.repo, 2)
        self.assertEqual([], r["different"])
        self.assertEqual(21, r["files"])
        self.assertGreater(r["index"]["bytes"], 0)
        self.assertEqual(len(bench.TIMED), len(r["queries"]))
        self.assertTrue(all(len(q["ripgrep_ms"]) == len(q["redvig_ms"]) == 2 for q in r["queries"]))
        self.assertEqual(20, next(q["lines"] for q in r["queries"] if q["args"] == ["-n", "TODO"]))

    def test_different_output_gets_no_time(self):
        fake = self.base / "fake"
        # Loses the first line of each search.
        fake.write_text(f"#!/bin/sh\n[ \"$1\" = rg ] || exec '{REDVIG}' \"$@\"\n"
                        f"out=$('{REDVIG}' \"$@\"); code=$?\nprintf '%s\\n' \"$out\" | sed 1d\nexit $code\n")
        fake.chmod(0o755)
        r = bench.measure(self.tools(fake), "tiny", self.repo, 1)
        self.assertIn(["-n", "TODO"], r["different"])
        self.assertNotIn(["-n", "TODO"], [q["args"] for q in r["queries"]])

    def test_only_the_clean_commit_is_measured(self):
        self.assertEqual(0, bench.check_tree(self.repo, self.commit))
        with self.assertRaises(SystemExit):
            bench.check_tree(self.repo, "0" * 40)
        (self.repo / "new.txt").write_text("not committed\n")
        with self.assertRaises(SystemExit):
            bench.check_tree(self.repo, self.commit)

    def test_fetch_gets_the_commit(self):
        clone = self.base / "clones/tiny"
        bench.fetch(clone, self.repo.as_uri(), self.commit)
        self.assertEqual(0, bench.check_tree(clone, self.commit))

    def test_readme_shows_the_committed_results(self):
        readme = (bench.HERE / "README.md").read_text("utf-8")
        data = json.loads((bench.HERE / "results.json").read_text("utf-8"))
        self.assertEqual(bench.render(readme, data), readme, "run bench.py --render results.json")

    def test_search_page_shows_the_committed_results(self):
        data = json.loads((bench.HERE / "results.json").read_text("utf-8"))
        shown = tomllib.loads((bench.HERE.parent.parent / "website/data/search_benchmark.toml").read_text("utf-8"))
        self.assertEqual("redvig " + data["redvig"]["version"].split("-")[0], shown["redvig"])
        self.assertEqual([r["name"] for r in data["repositories"]], [r["name"] for r in shown["repositories"]])
        for repository, row in zip(data["repositories"], shown["repositories"]):
            absent = next(q for q in repository["queries"] if q["args"] == ["-n", "zzzznotfound"])
            self.assertEqual(row["ripgrep_ms"], round(median(absent["ripgrep_ms"])))
            self.assertEqual(row["redvig_ms"], round(median(absent["redvig_ms"])))
            build = repository["index"]["build_ms"]
            self.assertEqual(row["index_s"], round((median(build) if isinstance(build, list) else build) / 1000, 1))

    def test_homepage_shows_the_warm_results(self):
        """The table of the homepage has the medians over the random names of warm.json."""
        warm = json.loads((bench.HERE / "warm.json").read_text("utf-8"))
        shown = tomllib.loads((bench.HERE.parent.parent / "website/data/speed.toml").read_text("utf-8"))
        self.assertEqual(warm["redvig"].split("-")[0], shown["version"])
        self.assertEqual(len(shown["search"]), len(warm["repositories"]))
        for repository in warm["repositories"]:
            row = next(r for r in shown["search"] if r["repository"].lower() == repository["name"])
            ms = repository["ms"]
            self.assertEqual((row["repository"].lower(), row["files"]), (repository["name"], repository["files"]))
            self.assertEqual(shown["names_large" if row["files"] > 150_000 else "names"], len(repository["names"]))
            self.assertEqual(row["rg_ms"], round(median(ms["word"]["ripgrep"])))
            self.assertEqual(row["redvig_ms"], round(median(ms["word"]["redvig"])))
            self.assertEqual(row["refs_ms"], round(median(ms["refs"]["redvig"])))
            self.assertEqual(row["def_ms"], round(median(ms["def"]["redvig"])))
            if "grep" in ms:
                self.assertEqual(row["grep_ms"], round(median(ms["grep"]["grep"])))
                self.assertEqual(row["redvig_grep_ms"], round(median(ms["grep"]["redvig"])))


    def test_headline_is_the_published_measurement(self):
        """The number at the top of the homepage and on the card is the run with 0.11.1, not the later table."""
        root = bench.HERE.parent.parent
        shown = tomllib.loads((root / "website/data/speed.toml").read_text("utf-8"))["headline"]
        warm = json.loads((bench.HERE / f"warm-{shown['redvig']}.json").read_text("utf-8"))
        self.assertEqual(shown["redvig"], warm["redvig"].split("-")[0])
        repository = next(r for r in warm["repositories"] if r["name"] == shown["repository"])
        word = repository["ms"]["word"]
        self.assertEqual((shown["files"], shown["names"]), (repository["files"], len(repository["names"])))
        self.assertEqual(shown["rg_ms"], round(median(word["ripgrep"])))
        self.assertEqual(shown["redvig_ms"], round(median(word["redvig"])))
        times = round(shown["rg_ms"] / shown["redvig_ms"])
        card = (root / "brand/assets/social-card.svg").read_text("utf-8")
        for text in (f"{times}×", f"{shown['rg_ms']:,} ms", f">{shown['redvig_ms']} ms<", f"redvig {shown['redvig']}"):
            self.assertIn(text, card)
            self.assertIn(text.strip("<>"), (bench.HERE.parent / "NUMBERS.md").read_text("utf-8"))


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1])
