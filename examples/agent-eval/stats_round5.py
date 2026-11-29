"""Round 5 numbers from `desktop.py collect` rows: per cell (task x model x arm) the pass rate and
the median and min-max of time, work tool calls and output tokens; over pairs (off5 run k against
v025 run k of the same task and model) an exact two-sided sign test and a Wilcoxon signed-rank test.

    python3 examples/agent-eval/stats_round5.py docs/benchmarks/data/agent-runs-round5.jsonl
"""
import collections
import itertools
import json
import math
import statistics
import sys

METRICS = (("seconds", "s"), ("tool_calls", "calls"), ("out", "out tokens"))


def val(r, m):
    return r["tokens"]["output"] if m == "out" else r[m]


def model(r):
    return "Haiku" if "haiku" in (r.get("model") or "") else "Sonnet"


def sign_test(diffs):
    """Two-sided exact binomial p for the signs of non-zero differences."""
    pos, neg = sum(d > 0 for d in diffs), sum(d < 0 for d in diffs)
    n = pos + neg
    if not n:
        return pos, neg, 1.0
    k = min(pos, neg)
    p = sum(math.comb(n, i) for i in range(k + 1)) / 2 ** n
    return pos, neg, min(1.0, 2 * p)


def wilcoxon(diffs):
    """Two-sided exact Wilcoxon signed-rank p (ties get average ranks; the null distribution is
    computed on doubled ranks, so it stays exact with half ranks). Zeros are dropped."""
    d = [x for x in diffs if x != 0]
    n = len(d)
    if not n:
        return None, 1.0
    order = sorted(range(n), key=lambda i: abs(d[i]))
    ranks = [0.0] * n
    i = 0
    while i < n:
        j = i
        while j + 1 < n and abs(d[order[j + 1]]) == abs(d[order[i]]):
            j += 1
        for k in range(i, j + 1):
            ranks[order[k]] = (i + j) / 2 + 1
        i = j + 1
    w_plus = sum(r for r, x in zip(ranks, d) if x > 0)
    r2 = [int(round(2 * r)) for r in ranks]
    total = sum(r2)
    dist = collections.Counter({0: 1})
    for r in r2:
        nxt = collections.Counter()
        for s, c in dist.items():
            nxt[s] += c
            nxt[s + r] += c
        dist = nxt
    obs = int(round(2 * w_plus))
    lo = min(obs, total - obs)
    p = sum(c for s, c in dist.items() if s <= lo) / 2 ** n
    return w_plus, min(1.0, 2 * p)


def fmt(xs, unit=""):
    if not xs:
        return "-"
    med = statistics.median(xs)
    f = (lambda v: f"{v / 1000:.1f}k") if unit == "k" else (lambda v: f"{v:g}")
    return f"{f(med)} ({f(min(xs))}-{f(max(xs))})"


def main(path):
    rows = [json.loads(l) for l in open(path) if l.strip()]
    cells = collections.defaultdict(list)
    for r in rows:
        cells[(r["task"], model(r), r["arm"])].append(r)
    print("| Task | Model | Arm | Pass | Seconds | Tool calls | Output tokens | Budget hit |")
    print("|---|---|---|---|---|---|---|---|")
    for (t, m, a) in sorted(cells):
        rs = cells[(t, m, a)]
        print(f"| {t} | {m} | {a} | {sum(r['pass'] for r in rs)}/{len(rs)} | {fmt([r['seconds'] for r in rs])} | "
              f"{fmt([r['tool_calls'] for r in rs])} | {fmt([r['tokens']['output'] for r in rs], 'k')} | "
              f"{sum(1 for r in rs if r.get('round5', {}).get('budget_hit'))} |")
    pairs = []
    for (t, m, a), rs in cells.items():
        if a != "off5":
            continue
        g = {r["rep"]: r for r in cells.get((t, m, "v025"), [])}
        for r in sorted(rs, key=lambda r: r["rep"]):
            if r["rep"] in g:
                pairs.append((t, m, r, g[r["rep"]]))
    print(f"\npairs: {len(pairs)}")
    groups = {"all": pairs, "new tasks": [p for p in pairs if p[0] in ("py-settle", "node-quote", "py-sync")],
              "round 4 tasks": [p for p in pairs if p[0] not in ("py-settle", "node-quote", "py-sync")],
              "Sonnet": [p for p in pairs if p[1] == "Sonnet"], "Haiku": [p for p in pairs if p[1] == "Haiku"]}
    for name, ps in groups.items():
        if not ps:
            continue
        print(f"\n{name} ({len(ps)} pairs); difference = off - v025, so positive means Glint used less")
        for m, label in METRICS:
            diffs = [val(o, m) - val(g, m) for _, _, o, g in ps]
            pos, neg, sp = sign_test(diffs)
            w, wp = wilcoxon(diffs)
            print(f"  {label:<11} off median {statistics.median([val(o, m) for *_, o, _ in ps]):g}, v025 median "
                  f"{statistics.median([val(g, m) for *_, g in ps]):g}; Glint less in {pos}, more in {neg}, equal "
                  f"{len(diffs) - pos - neg}; sign test p={sp:.3f}; Wilcoxon p={wp:.3f}")
        po, pg = sum(o["pass"] for *_, o, _ in ps), sum(g["pass"] for *_, g in ps)
        only_g = sum(1 for *_, o, g in ps if g["pass"] and not o["pass"])
        only_o = sum(1 for *_, o, g in ps if o["pass"] and not g["pass"])
        # McNemar's exact test on discordant pairs is the sign test on them.
        _, _, mp = sign_test([1] * only_g + [-1] * only_o)
        print(f"  pass       off {po}/{len(ps)}, v025 {pg}/{len(ps)}; only Glint passed {only_g}, only off {only_o}; exact McNemar p={mp:.3f}")
    feats = collections.Counter()
    for r in rows:
        if r["arm"] == "v025":
            for k, v in r.get("round5", {}).get("features", {}).items():
                feats[k] += bool(v)
            for g in r.get("round5", {}).get("glint_args", []):
                feats["call " + g["tool"] + ("" if not g["input"].get("action") else " action=" + g["input"]["action"])
                      + (" diff" if g["input"].get("diff") else "")] += 1
    print("\nv025 feature use (runs, or calls for 'call ...'):")
    for k, v in sorted(feats.items()):
        print(f"  {k}: {v}")
    peeks = [(r["task"], r["arm"], r["rep"], p) for r in rows for p in r.get("round5", {}).get("peeks", [])]
    print(f"\nlooks outside the run folder: {len(peeks)}")
    for p in peeks[:20]:
        print("  ", p)


if __name__ == "__main__":
    main(sys.argv[1])
