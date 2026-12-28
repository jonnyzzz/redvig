#!/usr/bin/env python3
"""The public numbers of the agent benchmark.

  export.py runs SERIES_DIRECTORY > results/VERSION.json   the numbers of each run, without its transcript
  export.py site > ../../website/data/agent_benchmark.json what /benchmarks/ shows, from results/*.json

The second file must always come from the first ones: agentbench_test.py compares them.
"""
import json
import random
import sys
from collections import defaultdict
from pathlib import Path
from statistics import median

import analyze

HERE = Path(__file__).parent
FIELDS = ("task", "condition", "run", "position", "repository", "solved", "missed", "extra", "timeout", "seconds",
          "turns", "input_tokens", "cached_tokens", "output_tokens", "tool_calls")


def runs(directory):
    rows = [json.loads(f.read_text()) for f in Path(directory).glob("*/[ab]/*/result.json")]
    series = json.loads((Path(directory) / "series.json").read_text())
    return {"redvig": series["config"]["redvig"][0], "kilo": series["config"]["kilo"][0], "started": min(r["started"] for r in rows)[:10],
            "runs": [{k: r[k] for k in FIELDS} for r in sorted(rows, key=lambda r: r["position"])]}



def site(files):
    out = []
    for file in files:
        data = json.loads(file.read_text())
        groups = defaultdict(lambda: {"a": [], "b": []})
        for r in sorted(data["runs"], key=lambda r: (r["task"], r["condition"], r["run"])):  # as analyze.py reads them
            r["uncached"] = max(1, r["input_tokens"] - r["cached_tokens"])
            groups[r["task"]][r["condition"]].append(r)
        generator = random.Random(1)
        p = analyze.solved_rate(groups, generator)[2]
        everything = {}
        for m in analyze.MEASURES:
            value, low, high = analyze.overall(groups, m, generator)
            everything[m] = {"ratio": round(value, 2), "low": round(low, 2), "high": round(high, 2), "noise": low <= 1 <= high}
        tasks, repositories = [], defaultdict(list)
        for name, g in groups.items():
            described = json.loads((HERE / "tasks" / name / "task.json").read_text())
            row = {"name": name, "repository": described["repository"], "kind": described["type"]}
            for c in "ab":
                row[c] = {"solved": sum(r["solved"] for r in g[c]), "runs": len(g[c]), **{
                    m: median(r[m] for r in g[c]) for m in ("seconds", "input_tokens", "turns")}}
            for m in ("seconds", "input_tokens"):
                q = analyze.mann_whitney([r[m] for r in g["a"]], [r[m] for r in g["b"]])
                row[m] = {"ratio": round(row["b"][m] / row["a"][m], 2), "noise": q >= 0.01}
            row["used"] = sum(any(k.startswith("redvig") for k in r["tool_calls"]) for r in g["b"])
            tasks.append(row)
            repositories[row["repository"]].append(row)
        order = ["intellij-community", "keycloak", "kubernetes", "linux"]
        out.append({
            "redvig": data["redvig"], "kilo": data["kilo"], "started": data["started"], "runs": len(data["runs"]),
            "solved_p": round(p, 2), "solved": {c: sum(r["solved"] for r in data["runs"] if r["condition"] == c) for c in "ab"},
            "each": len(data["runs"]) // 2, "all": everything,
            "repositories": [{"name": n, **{m: round(analyze.geometric([t["b"][m] / t["a"][m] for t in repositories[n]]), 2)
                                            for m in ("seconds", "input_tokens")}} for n in order],
            "tasks": sorted(tasks, key=lambda t: (order.index(t["repository"]), t["name"])),
        })
    return out


def trials(file, samples=2000):
    """Each trial: the ratios to the runs without redvig, as geometric means over the questions."""
    data, out = json.loads(file.read_text()), []
    for trial in data["trials"]:
        runs = defaultdict(list)
        for r in trial["runs"]:
            runs[r["question"], r["variant"]].append(r)
        names = list(data["questions"])

        def ratio(variant, measure, pick):
            return analyze.geometric([analyze.geometric([r[measure] for r in pick(runs[q, variant])]) /
                                      analyze.geometric([r[measure] for r in pick(runs[q, "none"])]) for q in names])

        def interval(variant, measure):
            generator = random.Random(1)
            drawn = sorted(ratio(variant, measure, lambda v: generator.choices(v, k=len(v))) for _ in range(samples))
            low, high = drawn[int(0.025 * samples)], drawn[int(0.975 * samples) - 1]
            return {"ratio": round(ratio(variant, measure, lambda v: v), 2), "low": round(low, 2), "high": round(high, 2), "noise": low <= 1 <= high}

        def mean(variant, measure, digits=None):
            return round(sum(r[measure] for q in names for r in runs[q, variant]) / sum(len(runs[q, variant]) for q in names), digits)
        variants = [{"id": v, "title": t, "calls_mean": round(sum(sum(r["tool_calls"].values()) for q in names for r in runs[q, v]) / sum(len(runs[q, v]) for q in names), 1),
                     "seconds_mean": mean(v, "seconds", 1), "tokens_mean": mean(v, "input_tokens"),
                     **({} if v == "none" else {m: interval(v, m) for m in ("seconds", "input_tokens")})}
                    for v, t in trial["variants"].items()]
        out.append({"date": trial["date"], "model": trial["model"], "missed": sum(trial.get("missed", {}).values()), "runs": len(trial["runs"]), "each": len(runs[names[0], "none"]), "variants": variants, "questions": [
            {"name": q, "repository": data["questions"][q]["repository"], "text": data["questions"][q]["short"],
             **{v: {m: median(r[m] for r in runs[q, v]) for m in ("seconds", "input_tokens")} for v in trial["variants"]}}
            for q in names]})
    return out


def descriptions(file):
    data = json.loads(file.read_text())
    runs = {v: [r for r in data["runs"] if r["variant"] == v] for v in data["variants"]}
    return {"questions": len(data["questions"]), "runs": len(data["runs"]), "variants": [
        {"id": v, "title": data["variants"][v], "runs": len(rs), "right": sum(r["right"] for r in rs),
         **{m: median(r[m] for r in rs) for m in ("seconds", "input_tokens")}} for v, rs in runs.items()]}


def agents(file):
    data = json.loads(file.read_text())
    out = []
    for key, agent in data["agents"].items():
        row = dict(agent, questions=[])
        for q in dict.fromkeys(r["question"] for r in data["runs"]):
            mine = [r for r in data["runs"] if (r["agent"], r["question"]) == (key, q)]
            variants = list(dict.fromkeys(r["variant"] for r in mine))
            row["questions"].append({"name": q, **{v: {m: median(r[m] for r in mine if r["variant"] == v)
                                                       for m in ("seconds", "input_tokens")} for v in variants}})
        # The way to call redvig that the website recommends for this agent.
        row["best"] = "shell" if "shell" in variants else "mcp"
        for m in ("seconds", "input_tokens"):
            row[m] = {v: round(sum(q[v][m] for q in row["questions"])) for v in variants}
        out.append(row)
    return out


def index(file):
    data = json.loads(file.read_text())
    return {"redvig": data["redvig"], "repositories": [
        {"name": n, **{k: round(median(b[k + "_seconds"] for b in data["builds"][n]), 1) for k in ("text", "symbols")}}
        for n in ("keycloak", "kubernetes", "intellij-community", "linux")]}


def everything():
    results = HERE / "results"
    others = json.loads((results / "agents.json").read_text())
    return {"agent_runs": len(others["runs"]), "agent_hint": others["hint"], "series": site(sorted(results.glob("[0-9]*.json"), reverse=True)), "trials": trials(results / "trials.json"),
            "descriptions": descriptions(results / "descriptions.json"),
            "agents": agents(results / "agents.json"), "index": index(results / "index.json")}


def main():
    if sys.argv[1] == "runs":
        print(json.dumps(runs(sys.argv[2]), indent=1))
    else:
        print(json.dumps(everything(), indent=1))


if __name__ == "__main__":
    main()
