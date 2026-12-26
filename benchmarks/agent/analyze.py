#!/usr/bin/env python3
"""The analysis that README.md plans, from the results of a series. Usage: analyze.py SERIES_DIRECTORY > tables.md"""
import json
import math
import random
import sys
from collections import defaultdict
from itertools import combinations
from pathlib import Path
from statistics import median

MEASURES = {"seconds": "Seconds", "turns": "Turns", "input_tokens": "Input tokens", "uncached": "Input, not cached",
            "output_tokens": "Output tokens"}
SAMPLES = 10_000


def mann_whitney(a, b):
    """The exact two-sided p value, from all ways to divide the values, so that ties need no care."""
    values = a + b

    def u(chosen):
        x = [values[i] for i in chosen]
        y = [values[i] for i in range(len(values)) if i not in chosen]
        return sum((p > q) + 0.5 * (p == q) for p in x for q in y)

    middle = len(a) * len(b) / 2
    seen = abs(u(set(range(len(a)))) - middle)
    every = [abs(u(set(c)) - middle) for c in combinations(range(len(values)), len(a))]
    return sum(e >= seen - 1e-9 for e in every) / len(every)


def geometric(ratios):
    return math.exp(sum(map(math.log, ratios)) / len(ratios))


def overall(groups, measure, generator):
    """The geometric mean of the ratios of the medians, B to A, and its 95% bootstrap interval."""
    def ratio(pick):
        return geometric([median(pick([r[measure] for r in g["b"]])) / median(pick([r[measure] for r in g["a"]]))
                          for g in groups.values()])
    samples = sorted(ratio(lambda v: generator.choices(v, k=len(v))) for _ in range(SAMPLES))
    return ratio(lambda v: v), samples[int(0.025 * SAMPLES)], samples[int(0.975 * SAMPLES) - 1]


def solved_rate(groups, generator):
    """The solved rates of A and B, and the p value of a permutation within the tasks."""
    flags = [([r["solved"] for r in g["a"]], [r["solved"] for r in g["b"]]) for g in groups.values()]

    def difference(pairs):
        return sum(sum(b) / len(b) - sum(a) / len(a) for a, b in pairs) / len(pairs)

    seen, more = difference(flags), 0
    for _ in range(SAMPLES):
        shuffled = []
        for a, b in flags:
            both = a + b
            generator.shuffle(both)
            shuffled.append((both[:len(a)], both[len(a):]))
        more += abs(difference(shuffled)) >= abs(seen) - 1e-12
    rate = [sum(sum(p[i]) / len(p[i]) for p in flags) / len(flags) for i in (0, 1)]
    return rate[0], rate[1], (more + 1) / (SAMPLES + 1)


def spread(values):
    return f"{median(values):,.0f} ({min(values):,.0f}–{max(values):,.0f})"


def main():
    rows = [json.loads(f.read_text()) for f in sorted(Path(sys.argv[1]).glob("*/[ab]/*/result.json"))]
    groups = defaultdict(lambda: {"a": [], "b": []})
    for r in rows:
        r["uncached"] = max(1, r["input_tokens"] - r["cached_tokens"])
        groups[r["task"]][r["condition"]].append(r)
    if any(len(g["a"]) != len(g["b"]) for g in groups.values()):
        print("the series is not complete", file=sys.stderr)
        groups = {t: g for t, g in groups.items() if len(g["a"]) == len(g["b"])}
    generator = random.Random(1)

    a, b, p = solved_rate(groups, generator)
    print("### All tasks\n\n| Measure | B / A | 95% interval | |\n|---|--:|---|---|")
    for measure, title in MEASURES.items():
        value, low, high = overall(groups, measure, generator)
        print(f"| {title} | {value:.2f} | {low:.2f}–{high:.2f} | {'noise' if low <= 1 <= high else 'less with redvig' if value < 1 else 'more with redvig'} |")
    print(f"\nSolved: {a:.0%} without redvig, {b:.0%} with redvig, p = {p:.3f}{', noise' if p >= 0.05 else ''}.\n")

    print("### By task\n\nMedian, and in parentheses the smallest and the largest value.\n")
    print("| Task | | Solved | Missed | Extra | " + " | ".join(MEASURES.values()) + " |")
    print("|---|---|--:|--:|--:|" + "--:|" * len(MEASURES))
    for task, g in groups.items():
        for c in "ab":
            v = g[c]
            print(f"| `{task}` | {c.upper()} | {sum(r['solved'] for r in v)} of {len(v)} | {spread([r['missed'] for r in v])} "
                  f"| {spread([r['extra'] for r in v])} | " + " | ".join(spread([r[m] for r in v]) for m in MEASURES) + " |")
    print("\n### Differences by task\n\nB / A of the medians. Without p < 0.01 it is noise.\n")
    print("| Task | " + " | ".join(MEASURES.values()) + " |\n|---|" + "--:|" * len(MEASURES))
    for task, g in groups.items():
        cells = []
        for m in MEASURES:
            x, y = [r[m] for r in g["a"]], [r[m] for r in g["b"]]
            q = mann_whitney(x, y)
            cells.append(f"**{median(y) / median(x):.2f}** (p = {q:.3f})" if q < 0.01 else f"{median(y) / median(x):.2f}, noise")
        print(f"| `{task}` | " + " | ".join(cells) + " |")
    print("\n### By repository\n\n| Repository | Solved A | Solved B | " + " | ".join(MEASURES.values()) + " |\n|---|--:|--:|" + "--:|" * len(MEASURES))
    for name in sorted({r["repository"] for r in rows}):
        part = [g for g in groups.values() if g["a"][0]["repository"] == name]
        if not part:
            continue
        solved = [sum(r["solved"] for g in part for r in g[c]) for c in "ab"]
        total = sum(len(g["a"]) for g in part)
        print(f"| {name} | {solved[0]} of {total} | {solved[1]} of {total} | " + " | ".join(
            f"{geometric([median([r[m] for r in g['b']]) / median([r[m] for r in g['a']]) for g in part]):.2f}" for m in MEASURES) + " |")
    print("\n### All runs\n\n| Task | | Run | Solved | Missed | Extra | " + " | ".join(MEASURES.values()) + " | Load | Tool calls |")
    print("|---|---|--:|---|--:|--:|" + "--:|" * len(MEASURES) + "--:|---|")
    for r in sorted(rows, key=lambda r: r["position"]):
        calls = ", ".join(f"{k} {n}" for k, n in r["tool_calls"].items())
        print(f"| `{r['task']}` | {r['condition'].upper()} | {r['run']} | {'yes' if r['solved'] else 'timeout' if r['timeout'] else 'no'} "
              f"| {r['missed']} | {r['extra']} | " + " | ".join(f"{r[m]:,.0f}" for m in MEASURES) + f" | {r['load_before'][0]:.0f} | {calls} |")


if __name__ == "__main__":
    main()
