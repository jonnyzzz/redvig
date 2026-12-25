#!/usr/bin/env python3
"""Compares `redvig rg` with ripgrep on large repositories: README.md in this directory.

  bench.py --redvig PATH --rg PATH --repos DIR [--fetch] [--quick] [--out FILE]
  bench.py --render FILE     writes the tables of a result file into README.md
"""

import argparse
import collections
import datetime
import hashlib
import json
import os
import platform
import re
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent

REPOSITORIES = {
    "keycloak": ("https://github.com/keycloak/keycloak.git", "ce60841c614732531770409d53d214b48e085335"),
    "kubernetes": ("https://github.com/kubernetes/kubernetes.git", "ba09f9d4fb2456aba0c32ba9f06bc1a740aa5838"),
    "linux": ("https://github.com/torvalds/linux.git", "e6b0eb46651d498776aabd3d00e438187db6f289"),
    "intellij-community": ("https://github.com/JetBrains/intellij-community.git", "356390830f4c1a2fc7c8187322122c30688d0607"),
}

# Compared and timed. The last four are the ones where an index helps little or not at all.
TIMED = [
    ("no match", ["-n", "zzzznotfound"]),
    ("identifier", ["-n", "EXPORT_SYMBOL_GPL"]),
    ("regex", ["-n", r"\bstruct\s+mutex\b"]),
    ("ignore case", ["-n", "-i", "deadlock"]),
    ("common word", ["-n", "TODO"]),
    ("very common word, file names", ["-l", "return"]),
    ("very common word, lines", ["-n", "return"]),
    ("regex without fixed text", ["-n", r"\b[a-z]{3}[0-9]{7}\b"]),
    ("list of files", ["--files"]),
]

# Compared only: the options that agents use, and their corner cases.
COMPARED = [
    ["TODO"], ["-n", "EXPORT_SYMBOL"], ["-w", "-c", "main"], ["-l", "public static void"],
    ["-n", "-C2", "race condition"], ["-o", "-n", r"fn \w+_init"], ["--count-matches", "return"],
    ["-n", r"\bfoo\w*\("], ["-S", "-n", "Kernel"], ["-n", "-e", "foobar", "-e", "bazqux"], ["-F", "-n", "a[i]"],
    ["-tpy", "-n", "import os"], ["-g", "*.md", "-n", "install"], ["-g", "!*.md", "-l", "install"],
    ["--hidden", "-g", "!.git", "--files"], ["-n", "-U", r"\{\n\s*return"], ["-x", "-n", "}", "--max-depth=2"],
    ["--files-without-match", "the"], ["-n", "-v", "e", "-g", "*.txt"], ["-r", "X$1", "-n", r"get(\w+)Name"],
    ["--vimgrep", "mutex_lock"], ["--heading", "-n", "-A1", "deprecated"], ["-m1", "-n", "license"],
    ["-n", "-i", "straße|тест"], ["-n", r"^\s*#define\s+[A-Z]{12,}\b"], ["-b", "-n", "semaphore"],
    ["-M", "80", "-n", "Copyright"], ["-n", "--column", "unsafe"], ["-a", "-n", "PNG"],
    ["--no-ignore", "--hidden", "-g", "!.git", "-l", "password"], ["-n", "x", "-g", "*.json", "-m2"],
    ["-a", "-l", r"\x00"], ["-n", "-F", "--", "->"], ["-c", "--include-zero", "zebra"],
]


def git(*args, cwd):
    return subprocess.run(["git", "--no-optional-locks", *args], cwd=cwd, check=True, capture_output=True).stdout


def fetch(path, url, commit):
    path.mkdir(parents=True)
    git("init", "-q", cwd=path)
    git("fetch", "-q", "--depth=1", url, commit, cwd=path)
    git("checkout", "-q", "--detach", "FETCH_HEAD", cwd=path)


def check_tree(path, commit):
    """Exits unless the tree is the clean commit. Returns how many files a file
    system that ignores case could not check out, since another has the same name."""
    head = git("rev-parse", "HEAD", cwd=path).decode().strip()
    if head != commit:
        sys.exit(f"{path} is at {head}, not at {commit}")
    lower = collections.Counter(f.lower() for f in git("ls-files", "-z", cwd=path).split(b"\0"))
    # The tools run without the user's global ignore file, so git does too.
    status = git("-c", f"core.excludesFile={os.devnull}", "status", "--porcelain", "-z", cwd=path)
    entries = [e for e in status.split(b"\0") if e]
    dirty = [e for e in entries if e[:3] != b" M " or lower[e[3:].lower()] < 2]
    if dirty:
        sys.exit(f"{path} is not clean: {os.fsdecode(dirty[0])}")
    return len(entries)


class Tools:
    """The two programs, with a home directory of their own."""

    def __init__(self, redvig, rg, home):
        self.redvig, self.rg, self.home = str(redvig), str(rg), Path(home)
        drop = ("RIPGREP_CONFIG_PATH", "XDG_CONFIG_HOME", "REDVIG_NO_INDEX")
        self.env = {k: v for k, v in os.environ.items() if k not in drop}
        self.env.update(HOME=str(home), USERPROFILE=str(home), REDVIG_NO_UPDATE="1", REDVIG_NO_TELEMETRY="1")

    def run(self, command, cwd):
        """Exit code, output, and milliseconds until the output was read to its end."""
        start = time.perf_counter()
        p = subprocess.run(command, cwd=cwd, env=self.env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        return p.returncode, p.stdout, round((time.perf_counter() - start) * 1000, 2)

    # The arguments are the same for both.
    def commands(self, args):
        return [self.rg, *args, "./"], [self.redvig, "rg", *args, "./"]

    def index(self, cwd, *action):
        code, _, ms = self.run([self.redvig, "index", *action], cwd)
        if code != 0:
            sys.exit(f"redvig index failed with exit code {code}")
        return ms

    def compare(self, args, cwd):
        """Lines of output, or None when the tools differ. The order of files is not compared."""
        (code, out, _), (code2, out2, _) = (self.run(c, cwd) for c in self.commands(args))
        lines = out.splitlines()
        # Exit code 2 is an error of ripgrep: no reference to compare with.
        same = code in (0, 1) and code == code2 and sorted(lines) == sorted(out2.splitlines())
        return len(lines) if same else None

    def alternate(self, args, cwd, runs):
        """Times of ripgrep and of redvig; each one goes first in every second run."""
        commands, times = self.commands(args), ([], [])
        for i in range(runs):
            for tool in ((0, 1), (1, 0))[i % 2]:
                times[tool].append(self.run(commands[tool], cwd)[2])
        return times


def measure(tools, name, path, runs):
    """The result of one repository. Queries whose output differs are in `different`, without a time."""
    def say(text):
        print(f"{name}: {text}", file=sys.stderr, flush=True)

    result = {"name": name, "load_before": load()}
    files = [f for f in tools.run([tools.rg, "--files", "-0", "./"], path)[1].split(b"\0") if f]
    result["files"] = len(files)
    result["bytes"] = sum(os.lstat(os.path.join(os.fsencode(path), f)).st_size for f in files)

    say("index")
    tools.run([tools.rg, "-a", "-c", "zzzznotfound", "./"], path)  # Reads all files into the file cache.
    first = tools.commands(TIMED[0][1])[1]
    tools.index(path)
    build_ms, first_ms = [], []
    for _ in range(3):
        tools.index(path, "clear")
        build_ms.append(tools.index(path))
        tools.index(path, "clear")
        first_ms.append(tools.run(first, path)[2])
    stored = sum(f.stat().st_size for f in (tools.home / ".redvig/index").rglob("*") if f.is_file())
    result["index"] = {"bytes": stored, "build_ms": build_ms, "first_query_ms": first_ms}

    say(f"compare {len(COMPARED) + len(TIMED)} queries")
    different = [q for q in COMPARED if tools.compare(q, path) is None]
    result["queries"] = []
    for label, args in TIMED:
        lines = tools.compare(args, path)  # Also the run that warms the caches.
        if lines is None:
            different.append(args)
            continue
        say(f"time rg {' '.join(args)}")
        rg_ms, redvig_ms = tools.alternate(args, path, runs)
        result["queries"].append({"label": label, "args": args, "lines": lines, "ripgrep_ms": rg_ms, "redvig_ms": redvig_ms})
    result["compared"], result["different"] = len(COMPARED) + len(TIMED), different
    result["load_after"] = load()
    tools.index(path, "clear")
    for q in different:
        say(f"DIFFERENT OUTPUT: rg {' '.join(q)}")
    return result


def load():
    return round(os.getloadavg()[0], 2) if hasattr(os, "getloadavg") else None


def machine():
    def read(*command):
        try:
            return subprocess.run(command, capture_output=True, text=True).stdout.strip()
        except OSError:
            return ""

    cpu = read("sysctl", "-n", "machdep.cpu.brand_string")
    memory = read("sysctl", "-n", "hw.memsize")
    if sys.platform == "linux":
        found = re.search(r"model name\s*: (.*)", Path("/proc/cpuinfo").read_text())
        cpu = found[1] if found else ""
        memory = os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES")
    return {
        "cpu": cpu or platform.processor(), "architecture": platform.machine(), "cores": os.cpu_count(),
        "memory_gb": round(int(memory) / 2**30) if memory else None,
        "os": f"{platform.system()} {platform.release()}", "python": platform.python_version(),
    }


def program(path, tools):
    version = tools.run([str(path), "--version"], None)[1].decode().splitlines()[0]
    return {"version": version, "sha256": hashlib.sha256(Path(path).read_bytes()).hexdigest()}


def ms(times):
    return f"{statistics.median(times):,.0f} ({min(times):,.0f}–{max(times):,.0f})"


def tables(data):
    m, repos = data["machine"], data["repositories"]
    out = [
        f"{m['cpu']}, {m['cores']} cores, {m['memory_gb']} GB, {m['os']}, {data['date']}. "
        f"redvig {data['redvig']['version']}, {data['ripgrep']['version']}. {data['runs']} runs of each query and tool. "
        "Times are in milliseconds: the median, and in parentheses the fastest and the slowest run.",
        "",
        "| Repository | Files | Size, MB | Queries with equal output | Index size, MB | Index build | First query, without an index | Load average before, after |",
        "|---|--:|--:|--:|--:|--:|--:|--:|",
    ]
    for r in repos:
        i = r["index"]
        out.append(
            f"| {r['name']} | {r['files']:,} | {r['bytes'] / 1e6:,.0f} | {r['compared'] - len(r['different'])} of {r['compared']} "
            f"| {i['bytes'] / 1e6:,.0f} | {ms(i['build_ms'])} | {ms(i['first_query_ms'])} | {r['load_before']}, {r['load_after']} |")
    for r in repos:
        out += ["", f"### {r['name']}", "", "| Query | Arguments | Lines | ripgrep | redvig | ripgrep / redvig |", "|---|---|--:|--:|--:|--:|"]
        for q in r["queries"]:
            ratio = statistics.median(q["ripgrep_ms"]) / statistics.median(q["redvig_ms"])
            out.append(f"| {q['label']} | `{' '.join(q['args'])}` | {q['lines']:,} | {ms(q['ripgrep_ms'])} | {ms(q['redvig_ms'])} | {ratio:.1f} |")
        out += [f"\nThe output differs, so there is no time: `{' '.join(q)}`" for q in r["different"]]
    return "\n".join(out) + "\n"


def render(readme, data):
    """The text of README.md with the tables between its two markers."""
    begin, end = "<!-- results: written by bench.py --render -->\n", "<!-- end of results -->\n"
    head, rest = readme.split(begin)
    return head + begin + "\n" + tables(data) + "\n" + end + rest.split(end)[1]


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--redvig", type=Path, help="the binary under test: a release, or built with --config=release")
    p.add_argument("--rg", type=Path, help="the ripgrep to compare with")
    p.add_argument("--repos", type=Path, help="the directory with the clones, one per repository name")
    p.add_argument("--fetch", action="store_true", help="fetch the clones that are missing in --repos")
    p.add_argument("--repo", action="append", choices=REPOSITORIES, help="only this repository; can be repeated")
    p.add_argument("--runs", type=int, default=6, help="runs of each timed query and tool, an even number (default: 6)")
    p.add_argument("--quick", action="store_true", help="keycloak only, 2 runs")
    p.add_argument("--out", type=Path, help="write the results as JSON")
    p.add_argument("--render", type=Path, metavar="FILE", help="only write the tables of this result file into README.md")
    a = p.parse_args()
    if a.render:
        readme = HERE / "README.md"
        text = render(readme.read_text("utf-8"), json.loads(a.render.read_text("utf-8")))
        readme.write_text(text, "utf-8")
        return 0
    if not (a.redvig and a.rg and a.repos):
        p.error("--redvig, --rg, and --repos are required")
    if a.runs < 2 or a.runs % 2:
        p.error("--runs must be even, so that each tool goes first equally often")
    redvig, rg = a.redvig.resolve(), a.rg.resolve()
    if any(part.endswith(("-fastbuild", "-dbg")) for part in redvig.parts):
        sys.exit(f"{redvig} is not optimized: build it with --config=release")
    if a.quick:
        a.repo, a.runs = ["keycloak"], 2

    names = a.repo or list(REPOSITORIES)
    trees = {}
    for name in names:
        url, commit = REPOSITORIES[name]
        path = (a.repos / name).resolve()
        if not path.exists() and a.fetch:
            print(f"{name}: fetch {commit}", file=sys.stderr, flush=True)
            fetch(path, url, commit)
        if not path.exists():
            sys.exit(f"{path} does not exist; --fetch gets it")
        trees[name] = (path, commit, check_tree(path, commit))

    if (load() or 0) > (os.cpu_count() or 1) / 4:
        print(f"warning: the load average is {load()}; other work distorts the times", file=sys.stderr)
    # The index of the user in ~/.redvig is not touched. A run that is stopped deletes its own, too.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    with tempfile.TemporaryDirectory(prefix="redvig-bench-") as home:
        tools = Tools(redvig, rg, home)
        data = {
            "date": datetime.date.today().isoformat(), "machine": machine(),
            "redvig": program(redvig, tools), "ripgrep": program(rg, tools), "runs": a.runs, "repositories": [],
        }
        for name, (path, commit, collisions) in trees.items():
            result = measure(tools, name, path, a.runs)
            data["repositories"].append({"commit": commit, "case_collisions": collisions, **result})
    if a.out:
        a.out.write_text(json.dumps(data, indent=1, ensure_ascii=False) + "\n", "utf-8")
    print(tables(data))
    return 1 if any(r["different"] for r in data["repositories"]) else 0


if __name__ == "__main__":
    sys.exit(main())
