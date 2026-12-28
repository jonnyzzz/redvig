#!/usr/bin/env python3
"""The time of one command when the index is there: random names, redvig against the tools that an agent has without it.

    warm.py REDVIG RIPGREP OUTPUT.json NAME=DIRECTORY...

The names are functions and types from random files, by a fixed seed, so nobody picks those that look good. A first call
of each command, which is not counted, builds the index and warms the file cache. Both tools must give the same lines.
The grep of the system is slow, so it runs once for each of three names, and only in the repositories of GREP.
A repository with more than 150,000 files gets half of the names. An OUTPUT.json that is there is continued.
"""
import json, os, platform, random, re, statistics, subprocess, sys, time

NAMES = 12
RUNS = 3
ENV = {**os.environ, "REDVIG_ANALYTICS": "0", "REDVIG_NO_UPDATE": "1"}
SOURCE = re.compile(r"\.(c|h|cc|cpp|cs|go|java|kt|ts)$")
GREP = {"linux", "kubernetes", "keycloak"}
MANY = 150_000


def run(command, cwd):
    start = time.perf_counter()
    done = subprocess.run(command, cwd=cwd, env=ENV, stdin=subprocess.DEVNULL, capture_output=True)
    if done.returncode > 1:
        sys.exit(f"{command}: {done.stderr.decode()[:300]}")
    return (time.perf_counter() - start) * 1000, done.stdout


def lines(output):
    return sorted(line.removeprefix(b"./") for line in output.splitlines())


def names(redvig, root):
    """Names that a program declares, each from another file."""
    pick = random.Random(2026)
    files = [f for f in run(["git", "ls-files"], root)[1].decode().splitlines() if SOURCE.search(f)]
    pick.shuffle(files)
    found = []
    for file in files:
        outline = run([redvig, "outline", file], root)[1].decode()
        here = sorted(set(re.findall(r"\b([A-Za-z][A-Za-z0-9_]{7,})\b(?=\()|(?:class|struct|interface|type) ([A-Za-z]\w{7,})", outline)))
        here = [a or b for a, b in here]
        if here:
            found.append(pick.choice(here))
        if len(found) == NAMES:
            return found
    sys.exit("too few names")


def main():
    redvig, rg, out, *repositories = sys.argv[1:]
    version = run([redvig, "--version"], "/")[1].decode().split()[-1]
    result = {"redvig": version, "ripgrep": run([rg, "--version"], "/")[1].decode().split()[1],
              "machine": platform.platform(), "cpus": os.cpu_count(), "runs": RUNS, "repositories": []}
    if os.path.exists(out):
        with open(out) as f:
            before = json.load(f)
        if any(before[k] != result[k] for k in ("redvig", "ripgrep", "machine", "runs")):
            sys.exit(f"{out} is of other tools or of another machine")
        result = before
    for item in repositories:
        name, root = item.split("=", 1)
        if any(r["name"] == name for r in result["repositories"]):
            continue
        files = len(run(["git", "ls-files"], root)[1].splitlines())
        words = names(redvig, root)[: NAMES // 2 if files > MANY else NAMES]
        gone = [w[::-1] + "Zq" for w in words]
        kinds = [
            ("word", words, lambda w: [rg, "-nw", w, "."], lambda w: [redvig, "rg", "-nw", w, "."]),
            ("absent", gone, lambda w: [rg, "-n", w, "."], lambda w: [redvig, "rg", "-n", w, "."]),
            ("grep", words[:3], lambda w: ["/usr/bin/grep", "-rnw", "--exclude-dir=.git", w, "."], lambda w: [redvig, "grep", "-rnw", w, "."]),
            ("refs", words, None, lambda w: [redvig, "refs", w]),
            ("def", words, None, lambda w: [redvig, "def", w]),
        ]
        row = {"name": name, "files": files,
               "commit": run(["git", "rev-parse", "HEAD"], root)[1].decode().strip(), "names": words, "ms": {}}
        for kind, args, usual, ours in kinds:
            times = {}
            if kind == "grep" and name not in GREP:
                continue
            for tool, command in (("grep" if kind == "grep" else "ripgrep", usual), ("redvig", ours)):
                if not command:
                    continue
                run(command(args[0]), root)
                runs = 1 if tool == "grep" else RUNS
                times[tool] = [round(statistics.median(run(command(a), root)[0] for _ in range(runs)), 1) for a in args]
            if usual:
                different = [a for a in args if lines(run(usual(a), root)[1]) != lines(run(ours(a), root)[1])]
                if different:
                    sys.exit(f"{name} {kind}: other output for {different}")
            row["ms"][kind] = times
            print(name, kind, {t: (round(statistics.median(v)), round(min(v)), round(max(v))) for t, v in times.items()}, flush=True)
        result["repositories"].append(row)
        with open(out, "w") as f:
            json.dump(result, f, indent=1)
            f.write("\n")


main()
