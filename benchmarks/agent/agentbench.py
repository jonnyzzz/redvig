#!/usr/bin/env python3
"""Benchmark of a coding agent with and without redvig. README.md has the method.

  agentbench.py build  --repos DIR --redvig-dir DIR     images, indexes, and the time to build the indexes
  agentbench.py verify                                  the checks against the truth and against no answer
  agentbench.py run    --series NAME [--runs N] [--tasks A,B]   runs what is missing; can be stopped and started
  agentbench.py report --series NAME                    a table of all runs
  agentbench.py secrets                                 fails when a secret is in a file that Git tracks or would add

The model server comes from the environment, or from the file that AGENTBENCH_ENV names, never from the repository:
AGENTBENCH_MODEL_URL, AGENTBENCH_MODEL_ID, and AGENTBENCH_SECRETS, a list of words that must not be published.
Results go to AGENTBENCH_OUT.
"""
import argparse
import datetime
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
CONFIG = json.loads((HERE / "config.json").read_text())
REDVIG, REDVIG_SHA = CONFIG["redvig"]
CONDITIONS = ("a", "b")
NETWORK, PROXY, RUN, CHECK, VERIFY = (
    "agentbench", "agentbench-proxy", "agentbench-run", "agentbench-check", "agentbench-verify")
# Seconds that an answer may take beyond what its tokens need.
STALL = 10
# Tokens a second. Of the 878 requests of the pilots, all but two were done within a second of this.
SLOWEST = 20
LIMITS = ["--cpus", str(CONFIG["cpus"]), "--memory", CONFIG["memory"], "--memory-swap", CONFIG["memory"]]


def settings():
    env = dict(os.environ)
    if name := env.get("AGENTBENCH_ENV"):
        for line in Path(name).read_text().splitlines():
            if "=" in line and not line.startswith("#"):
                key, value = line.split("=", 1)
                env.setdefault(key, value)
    return env


ENV = settings()


def need(name):
    if not ENV.get(name):
        sys.exit(f"{name} is not set")
    return ENV[name]


def docker(*args, check=True, **kwargs):
    result = subprocess.run(["docker", *map(str, args)], capture_output=True, **kwargs)
    if check and result.returncode:
        raise RuntimeError(f"docker {args[0]}: {result.stderr.decode(errors='replace')[-2000:]}")
    return result.stdout.decode(errors="replace").strip()


def image(repository, condition):
    return f"agentbench-{repository}-a" if condition == "a" else f"agentbench-{repository}-b:{REDVIG}"


def tasks():
    found = {}
    for file in sorted(HERE.glob("tasks/*/task.json")):
        found[file.parent.name] = json.loads(file.read_text())
    return found


# --- images -------------------------------------------------------------------------------------------------------

INDEX = """set -e
R=/opt/redvig/redvig
rg -uu -c zzzzqqqq . > /dev/null || true
t0=$(date +%s.%N); $R index > /dev/null
t1=$(date +%s.%N); $R symbols -e zzzzqqqq > /dev/null 2>&1 || true
t2=$(date +%s.%N)
echo "$t0 $t1 $t2 $(cat /sys/fs/cgroup/memory.peak) $(du -sb ~/.redvig/index | cut -f1)"
"""


def build(args):
    images = HERE / "images"
    pins = {k.upper(): v for k, v in CONFIG.items() if k in ("go", "ripgrep", "kilo")}
    names = {"GO": "GO", "RIPGREP": "RG", "KILO": "KILO"}
    options = ["--build-arg", "UBUNTU=" + CONFIG["ubuntu"]]
    for key, (version, sha) in pins.items():
        options += ["--build-arg", f"{names[key]}_VERSION={version}", "--build-arg", f"{names[key]}_SHA256={sha}"]
    docker("build", "-q", "-t", "agentbench-base", "-f", images / "base.Dockerfile", *options, images)
    out = Path(need("AGENTBENCH_OUT"))
    out.mkdir(parents=True, exist_ok=True)
    for name, repository in CONFIG["repositories"].items():
        bare = out / "git" / name
        if not bare.exists():
            subprocess.run(["git", "clone", "-q", "--bare", "--depth", "1", f"file://{Path(args.repos).resolve()}/{name}",
                            bare], check=True)
        docker("build", "-q", "-t", image(name, "a"), "-f", images / "repo.Dockerfile", "--build-arg",
               "BASE=agentbench-base", "--build-arg", "COMMIT=" + repository["commit"], "--build-arg", "REPO=" + name,
               "--build-arg", "PREPARE=" + repository.get("prepare", "true"), "--build-context", f"repo={bare}", images)
        plain = f"agentbench-{name}-redvig"
        docker("build", "-q", "-t", plain, "-f", images / "redvig.Dockerfile", "--build-arg",
               "REPO_IMAGE=" + image(name, "a"), "--build-arg", f"REDVIG_ARCHIVE=redvig-{REDVIG}-linux-arm64.tar.gz",
               "--build-arg", "REDVIG_SHA256=" + REDVIG_SHA, "--build-arg", "REDVIG_VERSION=" + REDVIG,
               "--build-context", f"redvig={Path(args.redvig_dir).resolve()}", images)
        # The indexes are built three times under the limits of a run; the last container becomes the image of B.
        times = []
        for n in range(3):
            docker("rm", "-f", RUN, check=False)
            line = docker("run", "--name", RUN, "--network", "none", *LIMITS, plain, "sh", "-c", INDEX).split()
            t0, t1, t2 = map(float, line[:3])
            times.append({"text_seconds": round(t1 - t0, 2), "symbols_seconds": round(t2 - t1, 2),
                          "peak_bytes": int(line[3]), "size_bytes": int(line[4]), "load": os.getloadavg()[0]})
        docker("commit", RUN, image(name, "b"))
        docker("rm", RUN)
        file = out / f"index-{REDVIG}.json"
        measured = json.loads(file.read_text()) if file.exists() else {}
        measured[name] = times
        file.write_text(json.dumps(measured, indent=2) + "\n")
        print(name, times, flush=True)


# --- the model server ---------------------------------------------------------------------------------------------


def metrics():
    with urllib.request.urlopen(need("AGENTBENCH_MODEL_URL") + "/metrics", timeout=20) as r:
        text = r.read().decode()

    def total(pattern):
        return sum(float(m) for m in re.findall(rf"^{pattern}(?:\{{[^}}]*\}})? (\S+)$", text, re.M))

    return {"requests": sum(float(m) for m in re.findall(
                r'^http_requests_total\{handler="/v1/(?:chat/completions|completions|responses|messages)"[^}]*\} (\S+)$', text, re.M)),
            "running": total("vllm:num_requests_running") + total("vllm:num_requests_waiting"),
            "queries": total("vllm:prefix_cache_queries_total"), "hits": total("vllm:prefix_cache_hits_total"),
            "prompt": total("vllm:prompt_tokens_total"), "generated": total("vllm:generation_tokens_total")}


def wait_until_idle(limit=6 * 3600):
    """Waits until no one uses the server for five seconds, and gives its counters."""
    start, quiet, last = time.time(), 0, None
    while time.time() - start < limit:
        try:
            now = metrics()
        except OSError as e:
            print("the model server does not answer:", type(e).__name__, flush=True)
            time.sleep(60)
            quiet, last = 0, None
            continue
        quiet = quiet + 1 if not now["running"] and last and last["requests"] == now["requests"] else 0
        if quiet >= 5:
            return now
        last = now
        time.sleep(1)
    sys.exit("the model server was busy or away for too long; start the same command again later")


def start_proxy():
    if subprocess.run(["docker", "network", "inspect", NETWORK], capture_output=True).returncode:
        docker("network", "create", "--internal", NETWORK)
    docker("rm", "-f", PROXY, check=False)
    docker("create", "--name", PROXY, "--network", NETWORK, "--network-alias", "model", "--memory", "512m",
           "-e", "MODEL_URL=" + need("AGENTBENCH_MODEL_URL"), "-e", "MODEL_ID=" + need("AGENTBENCH_MODEL_ID"),
           "agentbench-base", "python3", "/opt/bench/proxy.py")
    # The current one: a change of the proxy needs no new images.
    docker("cp", HERE / "images" / "proxy.py", f"{PROXY}:/opt/bench/proxy.py")
    docker("start", PROXY)
    docker("network", "connect", "bridge", PROXY)
    time.sleep(2)


# --- one run ------------------------------------------------------------------------------------------------------

READY = """cd /work/*; rg -uu -c zzzzqqqq . > /dev/null; mkdir -p /out
kilo --version 2>/dev/null | tail -1; git rev-parse HEAD; git status --porcelain | wc -l"""
READY_B = """cd /work/*; R=/opt/redvig/redvig; $R symbols -e zzzzqqqq > /dev/null 2>&1; $R rg zzzzqqqq > /dev/null
echo "$($R --version)"; $R index status"""


def awake():
    """Seconds on a clock that stands still while the computer sleeps."""
    return time.clock_gettime(time.CLOCK_UPTIME_RAW if sys.platform == "darwin" else time.CLOCK_MONOTONIC)


def stay_awake():
    """macOS sleeps on power too, and then requests break off. Ends with this process."""
    if sys.platform == "darwin":
        subprocess.Popen(["caffeinate", "-i", "-s", "-w", str(os.getpid())])


def index_state(text):
    """The version, and whether text and symbols are complete and equal to the disk."""
    lines = text.splitlines()
    symbols = re.search(r"^symbols +(\d+) of (\d+) shards", text, re.M)
    complete = bool(symbols and symbols[1] == symbols[2] and re.search(r"^differences +0 files", text, re.M)
                    and re.search(r"^up to date", text, re.M))
    return {"version": lines[0] if lines else None, "complete": complete, "status": lines[1:]}


def copy_out(container, source, target):
    subprocess.run(["docker", "cp", f"{container}:{source}", str(target)], capture_output=True)


def one_run(name, task, condition, directory):
    """Runs one task in a fresh container and writes everything into the directory. Returns the result."""
    before = wait_until_idle()
    clocks = time.time() - awake()
    docker("rm", "-f", RUN, check=False)
    docker("run", "-d", "--name", RUN, "--network", NETWORK, *LIMITS, image(task["repository"], condition), "sleep", "infinity")
    result = {"task": name, "condition": condition, "repository": task["repository"],
              "started": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")}
    try:
        kilo, commit, dirty = docker("exec", RUN, "sh", "-c", READY).splitlines()[-3:]
        if commit != CONFIG["repositories"][task["repository"]]["commit"] or dirty.strip() != "0":
            raise RuntimeError("the repository is not at its commit")
        result["versions"] = {"kilo": kilo, "commit": commit}
        if condition == "b":
            state = index_state(docker("exec", RUN, "sh", "-c", READY_B))
            if state["version"] != REDVIG or not state["complete"]:
                raise RuntimeError(f"the index is not complete: {state}")
            result["index_before"] = state
        docker("cp", HERE / "tasks" / name / "prompt.md", f"{RUN}:/out/prompt.md")
        docker("exec", PROXY, "sh", "-c", ": > /tmp/requests.jsonl; : > /tmp/asked; rm -f /tmp/first-request.json")
        result["load_before"] = os.getloadavg()
        subprocess.run(["docker", "exec", RUN, "/opt/bench/runner.sh", str(CONFIG["seconds"])], capture_output=True,
                       timeout=CONFIG["seconds"] + 120)
        result["load_after"] = os.getloadavg()
        after = wait_until_idle(1800)
        asleep = time.time() - awake() - clocks
        if condition == "b":
            state = index_state(docker("exec", RUN, "sh", "-c", "cd /work/*; R=/opt/redvig/redvig; echo \"$($R --version)\"; $R index status", check=False))
            result["index_after"] = state
            result["versions"]["redvig"] = state["version"]
        docker("exec", RUN, "sh", "-c", "cd /work/*; python3 /opt/bench/collect.py", check=False)
        memory = docker("exec", RUN, "sh", "-c", "cat /sys/fs/cgroup/memory.peak; grep oom_kill /sys/fs/cgroup/memory.events").split()
        result["memory_peak"], result["oom_kills"] = int(memory[0]), int(memory[2])
        copy_out(RUN, "/out/.", directory)
        copy_out(PROXY, "/tmp/requests.jsonl", directory)
        copy_out(PROXY, "/tmp/first-request.json", directory)
        result["asked"] = int(docker("exec", PROXY, "sh", "-c", "wc -l < /tmp/asked"))
    finally:
        docker("rm", "-f", RUN, check=False)
    measure(directory, result)
    server = {k: after[k] - before[k] for k in ("requests", "queries", "hits", "prompt", "generated")}
    result["server"] = server
    result["cached_tokens"] = int(server["hits"])
    problems = []
    if server["requests"] != result["turns"]:
        problems.append(f"the server had {server['requests']:.0f} requests, the run made {result['turns']}: someone else used it")
    if result["proxy_errors"] and not result["timeout"]:
        problems.append("requests to the model server failed: " + ", ".join(result["proxy_errors"]))
    if condition == "b" and result["versions"]["redvig"] != REDVIG:
        problems.append("redvig changed its version")
    if any(r.get("status") == 200 and not r.get("usage") and not r.get("error") for r in lines_of(directory / "requests.jsonl")) and not result["timeout"]:
        problems.append("an answer of the model server broke off")
    if result["asked"] != result["turns"] and not result["timeout"]:
        problems.append(f"{result['asked'] - result['turns']} requests had no answer when the run ended")
    if gap := stalled(lines_of(directory / "requests.jsonl")):
        problems.append(f"an answer of the model server took {gap:.0f} s too long")
    if asleep > 2:
        problems.append(f"the computer slept for {asleep:.0f} s")
    result["disturbed"] = problems
    result.update(score(name, task, directory))
    if result["timeout"]:
        result["solved"] = False
    return result


def stalled(requests):
    """The longest time that an answer took beyond what the model needs, when it is too long: then the network stood still."""
    over = max((r["end"] - r["start"] - r["usage"].get("completion_tokens", 0) / SLOWEST for r in requests if r.get("usage")), default=0)
    return over if over > STALL else 0


def lines_of(file):
    return [json.loads(line) for line in file.read_text().splitlines() if line.strip()] if file.exists() else []


def measure(directory, result):
    """Numbers that come from the files of a run."""
    start, end = (float((directory / f).read_text()) for f in ("start", "end"))
    code = int((directory / "exit").read_text())
    result.update(seconds=round(end - start, 2), exit=code, timeout=code in (124, 137))
    requests = lines_of(directory / "requests.jsonl")
    usage = [r.get("usage") or {} for r in requests]
    result.update(
        turns=len(requests),
        proxy_errors=[r.get("error") or f"status {r.get('status')}" for r in requests if r.get("error") or r.get("status") != 200],
        input_tokens=sum(u.get("prompt_tokens", 0) for u in usage),
        output_tokens=sum(u.get("completion_tokens", 0) for u in usage),
        first_input_tokens=usage[0].get("prompt_tokens", 0) if usage else 0,
        model_seconds=round(sum(r["end"] - r["start"] for r in requests), 2),
        tools_offered=requests[0]["tools"] if requests else 0)
    calls, failed, sessions = {}, 0, set()
    for row in lines_of(directory / "transcript.jsonl"):
        sessions.add(row["session"])
        part = row["part"]
        if part.get("type") == "tool":
            calls[part["tool"]] = calls.get(part["tool"], 0) + 1
            failed += part.get("state", {}).get("status") == "error"
    result.update(tool_calls=dict(sorted(calls.items())), failed_tool_calls=failed, sessions=len(sessions))


# --- checks -------------------------------------------------------------------------------------------------------


def items(text, repository):
    """The items of an answer, in one form: no root of the repository, no leading ./, and no quotes."""
    found = set()
    for line in text.splitlines():
        line = line.strip().strip("`").removeprefix("- ").strip("` ").removeprefix(f"/work/{repository}/").removeprefix("./")
        if line:
            found.add(line)
    return found


def score(name, task, directory):
    """Checks the answer or the patch in the directory. Missed and extra are counted apart."""
    if task["type"] == "list":
        truth = items((HERE / "tasks" / name / "truth.txt").read_text(), task["repository"])
        file = directory / "answer.txt"
        answer = items(file.read_text(errors="replace"), task["repository"]) if file.exists() else set()
        patch = directory / "patch"
        changed = patch.exists() and patch.stat().st_size > 0
        missed, extra = sorted(truth - answer), sorted(answer - truth)
        return {"solved": not missed and not extra and not changed, "missed": len(missed), "extra": len(extra), "expected": len(truth),
                "detail": {"missed": missed, "extra": extra, "changed_repository": changed}}
    docker("rm", "-f", CHECK, check=False)
    docker("run", "-d", "--name", CHECK, "--network", "none", *LIMITS, image(task["repository"], "a"), "sleep", "infinity")
    try:
        docker("exec", CHECK, "mkdir", "-p", "/check")
        docker("cp", HERE / "checks", f"{CHECK}:/check/checks")
        docker("cp", HERE / "tasks" / name, f"{CHECK}:/check/task")
        patch = directory / "patch"
        if patch.exists() and patch.stat().st_size:
            docker("cp", patch, f"{CHECK}:/check/patch")
            docker("exec", CHECK, "sh", "-c", "cd /work/*; git apply --whitespace=nowarn /check/patch && git add -A -N .")
        p = subprocess.run(["docker", "exec", CHECK, "sh", "-c", "cd /work/*; /check/task/check.sh"], capture_output=True)
        (directory / "check.txt").write_bytes(p.stdout + p.stderr)
        lines = p.stdout.decode(errors="replace").strip().splitlines()
        if not lines or not lines[-1].startswith("{"):
            raise RuntimeError(f"the check of {name} gave no verdict: {p.stderr.decode(errors='replace')[-500:]}")
        verdict = json.loads(lines[-1])
    finally:
        docker("rm", "-f", CHECK, check=False)
    return {"solved": not verdict["missed"] and not verdict["extra"], "missed": verdict["missed"], "extra": verdict["extra"],
            "expected": None, "detail": verdict["detail"]}


def verify(args):
    """Every check must accept the truth and refuse no answer. Truth lines must be in the repository."""
    bad = 0
    for name, task in tasks().items():
        if args.tasks and name not in args.tasks.split(","):
            continue
        with tempfile.TemporaryDirectory() as empty, tempfile.TemporaryDirectory() as right:
            nothing = score(name, task, Path(empty))
            solution = HERE / "tasks" / name / ("truth.txt" if task["type"] == "list" else "solution.sh")
            if task["type"] == "list":
                shutil.copy(solution, Path(right) / "answer.txt")
            else:
                docker("rm", "-f", VERIFY, check=False)
                docker("run", "-d", "--name", VERIFY, "--network", "none", *LIMITS, image(task["repository"], "a"), "sleep", "infinity")
                docker("cp", solution, f"{VERIFY}:/solution.sh")
                if (extra := HERE / "tasks" / name / "places.txt").exists():
                    docker("cp", extra, f"{VERIFY}:/places.txt")
                docker("exec", VERIFY, "sh", "-c", "mkdir -p /out; cd /work/*; sh /solution.sh && python3 /opt/bench/collect.py")
                copy_out(VERIFY, "/out/patch", right)
                docker("rm", "-f", VERIFY)
            full = score(name, task, Path(right))
        ok = full["solved"] and not nothing["solved"] and nothing["missed"]
        bad += not ok
        print("ok  " if ok else "BAD ", name, "nothing:", nothing["missed"], nothing["extra"], "| truth:", full["missed"],
              full["extra"], "" if ok else full["detail"], flush=True)
    sys.exit(1 if bad else 0)


# --- a series -----------------------------------------------------------------------------------------------------


def order(names, runs):
    """All pairs of a task and a condition once in each round, each round in another order."""
    generator = random.Random(CONFIG["seed"])
    for n in range(1, runs + 1):
        pairs = [(name, condition) for name in names for condition in CONDITIONS]
        generator.shuffle(pairs)
        for name, condition in pairs:
            yield n, name, condition


def run(args):
    check_secrets()
    all_tasks = tasks()
    names = args.tasks.split(",") if args.tasks else list(all_tasks)
    series = Path(need("AGENTBENCH_OUT")) / "series" / args.series
    commit = subprocess.run(["git", "-C", HERE, "log", "-1", "--format=%H", "--", "."], capture_output=True, text=True).stdout.strip()
    dirty = subprocess.run(["git", "-C", HERE, "status", "--porcelain", "--", "."], capture_output=True, text=True).stdout.strip()
    if dirty and not args.pilot:
        sys.exit("the harness has changes that are not committed; a measured series needs a frozen protocol")
    series.mkdir(parents=True, exist_ok=True)
    stamp = {"protocol": commit + ("+changes" if dirty else ""), "config": CONFIG, "pilot": args.pilot}
    file = series / "series.json"
    if file.exists() and not args.pilot and json.loads(file.read_text()) != stamp:
        sys.exit("this series was started with another protocol or configuration")
    file.write_text(json.dumps(stamp, indent=2) + "\n")
    stay_awake()
    start_proxy()
    plan = list(order(names, args.runs or CONFIG["runs"]))
    for position, (n, name, condition) in enumerate(plan, 1):
        final = series / name / condition / str(n)
        if (final / "result.json").exists():
            continue
        for attempt in range(1, 6):
            work = series / "attempts" / f"{name}-{condition}-{n}-{datetime.datetime.now():%Y%m%d%H%M%S}"
            work.mkdir(parents=True)
            try:
                result = one_run(name, all_tasks[name], condition, work)
            except (RuntimeError, OSError, subprocess.TimeoutExpired, ValueError) as e:
                (work / "failure.txt").write_text(f"{type(e).__name__}: {e}\n")
                print(f"{position}/{len(plan)} {name} {condition} {n}: the harness failed: {str(e)[:300]}", flush=True)
                time.sleep(30)
                continue
            result.update(run=n, position=position, attempt=attempt)
            (work / "result.json").write_text(json.dumps(result, indent=2) + "\n")
            if leaked := secrets_in(work):
                sys.exit(f"a secret is in the output of a run: {leaked}")
            print(f"{position}/{len(plan)} {name} {condition} {n}: {'solved' if result['solved'] else 'not solved'}, "
                  f"missed {result['missed']}, extra {result['extra']}, {result['seconds']:.0f} s, {result['turns']} turns, "
                  f"{result['input_tokens']} + {result['output_tokens']} tokens {result['disturbed'] or ''}", flush=True)
            if not result["disturbed"]:
                final.parent.mkdir(parents=True, exist_ok=True)
                work.rename(final)
                break
        else:
            sys.exit(f"{name} {condition} {n} failed or was disturbed five times")
    docker("rm", "-f", PROXY, check=False)


def report(args):
    series = Path(need("AGENTBENCH_OUT")) / "series" / args.series
    rows = [json.loads(f.read_text()) for f in sorted(series.glob("*/[ab]/*/result.json"))]
    print("| Task | | Run | Solved | Missed | Extra | Seconds | Turns | Input | Cached | Output | Tool calls |")
    print("|---|---|--:|---|--:|--:|--:|--:|--:|--:|--:|---|")
    for r in rows:
        calls = ", ".join(f"{k} {v}" for k, v in r["tool_calls"].items())
        print(f"| {r['task']} | {r['condition'].upper()} | {r['run']} | {'yes' if r['solved'] else 'timeout' if r['timeout'] else 'no'} "
              f"| {r['missed']} | {r['extra']} | {r['seconds']:.0f} | {r['turns']} | {r['input_tokens']} | {r['cached_tokens']} "
              f"| {r['output_tokens']} | {calls} |")


# --- secrets ------------------------------------------------------------------------------------------------------


def secret_words():
    words = [w for w in need("AGENTBENCH_SECRETS").split(",") if w]
    return [w.lower().encode() for w in words]


def secrets_in(directory):
    words = secret_words()
    return [str(f) for f in Path(directory).rglob("*") if f.is_file() and any(w in f.read_bytes().lower() for w in words)]


def check_secrets(args=None):
    """No secret may be in a file that Git tracks or would add, nor in a message of this branch."""
    words = secret_words()
    top = subprocess.run(["git", "-C", HERE, "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip()
    names = subprocess.run(["git", "-C", top, "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
                           capture_output=True, check=True).stdout.decode().split("\0")[:-1]
    found = [n for n in names if (Path(top) / n).is_file()
             and any(w in (Path(top) / n).read_bytes().lower() or w in n.lower().encode() for w in words)]
    log = subprocess.run(["git", "-C", top, "log", "-p", "origin/main..HEAD"], capture_output=True).stdout.lower()
    if any(w in log for w in words):
        found.append("the commits of this branch")
    if found:
        sys.exit("a secret is in: " + ", ".join(found))
    if args:
        print("no secret in", len(names), "files and the commits of this branch")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True)
    p = commands.add_parser("build")
    p.add_argument("--repos", required=True)
    p.add_argument("--redvig-dir", required=True)
    p.set_defaults(call=build)
    p = commands.add_parser("verify")
    p.add_argument("--tasks")
    p.set_defaults(call=verify)
    p = commands.add_parser("run")
    p.add_argument("--series", required=True)
    p.add_argument("--runs", type=int)
    p.add_argument("--tasks")
    p.add_argument("--pilot", action="store_true", help="allows changes that are not committed; never published")
    p.set_defaults(call=run)
    p = commands.add_parser("report")
    p.add_argument("--series", required=True)
    p.set_defaults(call=report)
    commands.add_parser("secrets").set_defaults(call=check_secrets)
    args = parser.parse_args()
    args.call(args)


if __name__ == "__main__":
    main()
