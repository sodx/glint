"""How fast is Glint's MCP server, and how much text does each tool hand an agent?

    python3 examples/agent-eval/bench_mcp.py \
        --repo glint=/path/to/glint --repo big=/path/to/big-repo --out bench.json

Starts a private glintd (own HOME, database and port, OTLP off), seeds a few events into each
repository's project (an exception whose stack points at real files, a slow query, a value, an
error log), then drives /mcp like an agent does: tools/list, then every read tool with typical
arguments. The code-intelligence tools (glint_fragile, glint_code_map, glint_callers) are timed
three ways: cold (no index anywhere), disk (glintd restarted, index loaded from HOME/.glint/index)
and warm (in memory). glintd's resident memory is sampled after each repository is indexed.

Costs nothing and never touches your own glintd, ~/.glint or ~/.claude. Tokens are estimated as
bytes / 4. Writing tools (clear, annotate, show, resume, eval_add) are not called.
"""
import argparse
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
CODE = re.compile(r"\.(py|js|mjs|ts|tsx|rs|php|go|rb|java)$")
DEF = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:def|fn|function)\s+([A-Za-z_][A-Za-z0-9_]{3,})", re.M)
INDEX_TOOLS = ("glint_fragile", "glint_code_map", "glint_callers")


def parse():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--repo", action="append", required=True, help="name=path of a git checkout (repeatable)")
    p.add_argument("--bin-dir", default=os.path.join(REPO, "target", "release"))
    p.add_argument("--port", type=int, default=23791)
    p.add_argument("--warm", type=int, default=5, help="warm repetitions per call (median reported)")
    p.add_argument("--out", help="write the full results as JSON here")
    p.add_argument("--private", default="", help="comma-separated repo names whose file and symbol names are left "
                   "out of --out (sizes and times stay), for results you commit to a public repository")
    p.add_argument("--real", help="also time the read-only HTTP twins (/v1/fragile, /v1/codemap, /v1/graph) on this "
                   "running glintd, e.g. http://127.0.0.1:23600, for projects it already knows (no MCP: MCP calls are logged)")
    return p.parse_args()


class Glintd:
    def __init__(self, a, home):
        self.a, self.home, self.url, self.proc = a, home, f"http://127.0.0.1:{a.port}", None

    def start(self):
        env = dict(os.environ, HOME=self.home, GLINT_DB=os.path.join(self.home, "glint.db"),
                   GLINT_ADDR=f"127.0.0.1:{self.a.port}", GLINT_OTLP_ADDR="off")
        log = open(os.path.join(self.home, "glintd.log"), "a")
        self.proc = subprocess.Popen([os.path.join(self.a.bin_dir, "glintd")], env=env, stdout=log, stderr=subprocess.STDOUT)
        for _ in range(200):
            try:
                self.get("/v1/info")
                return
            except Exception:
                time.sleep(0.05)
        sys.exit(f"glintd did not start; see {self.home}/glintd.log")

    def stop(self):
        if self.proc:
            self.proc.terminate()
            self.proc.wait(10)

    def rss_mb(self):
        out = subprocess.run(["ps", "-o", "rss=", "-p", str(self.proc.pid)], capture_output=True, text=True).stdout.strip()
        return round(int(out or 0) / 1024, 1)

    def get(self, path):
        with urllib.request.urlopen(urllib.request.Request(self.url + path, headers={"x-glint": "1"}), timeout=30) as r:
            return json.loads(r.read())

    def post(self, path, body, headers=None):
        h = {"content-type": "application/json", "x-glint": "1", **(headers or {})}
        req = urllib.request.Request(self.url + path, data=json.dumps(body).encode(), headers=h)
        with urllib.request.urlopen(req, timeout=300) as r:
            return r.read(), dict(r.headers)


class Mcp:
    """A minimal Streamable HTTP MCP client (JSON replies, no SSE), scoped to one project."""

    def __init__(self, d, project, root):
        self.d, self.n = d, 0
        self.h = {"x-glint-project": project, "x-glint-root": root, "accept": "application/json"}
        _, hdr = self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                         "clientInfo": {"name": "glint-bench", "version": "1"}})
        self.h["mcp-session-id"] = {k.lower(): v for k, v in hdr.items()}.get("mcp-session-id", "")

    def rpc(self, method, params):
        self.n += 1
        body, hdr = self.d.post("/mcp", {"jsonrpc": "2.0", "id": self.n, "method": method, "params": params}, self.h)
        return json.loads(body), hdr

    def call(self, tool, args):
        t = time.perf_counter()
        r, _ = self.rpc("tools/call", {"name": tool, "arguments": args})
        ms = (time.perf_counter() - t) * 1000
        text = "".join(c.get("text", "") for c in r.get("result", {}).get("content", []))
        err = r.get("error") or (r.get("result", {}).get("isError") and text[:200])
        return ms, text, err


def pick_files(root, n=3):
    """A few real source files with function definitions, preferring big ones outside tests."""
    files = subprocess.run(["git", "-C", root, "ls-files"], capture_output=True, text=True).stdout.split()
    found = []
    for f in files:
        if not CODE.search(f) or re.search(r"(^|/)(tests?|vendor|node_modules|fixtures?)/", f):
            continue
        try:
            src = open(os.path.join(root, f), errors="replace").read()
        except OSError:
            continue
        names = DEF.findall(src)
        if len(names) >= 3:
            found.append((len(src), f, names))
    found.sort(reverse=True)
    return [(f, names) for _, f, names in found[len(found) // 4:][:n]] or [(f, names) for _, f, names in found[:n]]


def seed(d, project, root, files):
    ev = []
    lang = {"py": "python", "rs": "rust", "php": "php", "js": "node", "mjs": "node", "ts": "node"}
    for i, (f, names) in enumerate(files):
        path = os.path.join(root, f)
        frames = [{"file": path, "line": 10 + j, "fn": n} for j, n in enumerate(names[:3])]
        ext = f.rsplit(".", 1)[-1]
        origin = {"lang": lang.get(ext, ext), "file": path, "line": 10, "cwd": root}
        run = f"bench-{project}-{i}"
        ev.append({"kind": "core.value", "project": project, "run": run, "origin": origin, "payload": {"value": {"step": i, "ok": True}}})
        ev.append({"kind": "sql.query", "project": project, "run": run, "origin": origin,
                   "payload": {"sql": "select * from orders where id = ?", "duration_ms": 900 + i}})
        ev.append({"kind": "core.log", "project": project, "run": run, "origin": origin, "meta": {"level": "error"}, "payload": {"message": f"bench failure {i} in {names[0]}"}})
        ev.append({"kind": "core.exception", "project": project, "run": run, "origin": origin,
                   "payload": {"class": "ValueError", "message": f"bad input {i}", "frames": frames}})
    for e in ev:
        e["v"] = 1
    d.post("/v1/events", ev)


def calls(files, first_id):
    f, names = files[0]
    return [
        ("glint_last_error", {}),
        ("glint_problems", {}),
        ("glint_events", {}),
        ("glint_events", {"level": "error"}),
        ("glint_runs", {}),
        ("glint_event", {"id": first_id}),
        ("glint_wait_for", {"timeout_s": 0, "lookback_s": 60}),
        ("glint_expect", {"expect": ["kind:core.value"], "no_errors": False, "timeout_s": 1, "lookback_s": 600}),
        ("glint_pauses", {}),
        ("glint_llm_calls", {}),
        ("glint_eval_candidates", {}),
        ("glint_eval_list", {}),
        ("glint_fragile", {}),
        ("glint_fragile", {"path": f}),
        ("glint_code_map", {}),
        ("glint_callers", {"symbol": names[0]}),
        ("glint_callers", {"symbol": names[0], "depth": 2}),
        ("glint_callers", {"file": f}),
        # Worst cases: a name every program has, several hops out.
        ("glint_callers", {"symbol": "main", "depth": 2}),
        ("glint_callers", {"symbol": "new", "depth": 1}),
        ("glint_code_map", {"path": os.path.dirname(f) or "."}),
    ]


def label(tool, args):
    extra = ",".join(f"{k}={v}" for k, v in args.items() if k in ("path", "file", "symbol", "depth", "level"))
    return tool + (f"({extra})" if extra else "")


def bench_repo(d, name, root, warm):
    files = pick_files(root)
    if not files:
        print(f"{name}: no source files found", file=sys.stderr)
        return None
    seed(d, name, root, files)
    first_id = (d.get(f"/v1/events?project={name}&limit=1").get("events") or [{}])[0].get("id", "")
    m = Mcp(d, name, root)
    out = {"repo": name, "files_git": len(subprocess.run(["git", "-C", root, "ls-files"], capture_output=True, text=True).stdout.split()),
           "sample": [f for f, _ in files], "calls": []}
    rss0 = d.rss_mb()
    for tool, args in calls(files, first_id):
        ms, text, err = m.call(tool, args)
        row = {"call": label(tool, args), "tool": tool, "args": args, "bytes": len(text.encode()), "tokens": len(text.encode()) // 4,
               "error": err or None, "first_ms": round(ms, 1), "text": text[:4000]}
        if tool in INDEX_TOOLS and not row.get("cold_ms"):
            row["cold_ms"] = round(ms, 1)
        ws = [m.call(tool, args)[0] for _ in range(warm)]
        row["warm_ms"] = round(statistics.median(ws), 1)
        row["warm_max_ms"] = round(max(ws), 1)
        out["calls"].append(row)
        print(f"  {name:<12} {row['call']:<52} first {row['first_ms']:>8.1f} ms  warm {row['warm_ms']:>7.1f} ms  {row['bytes']:>7} B  ~{row['tokens']:>5} tok" + (f"  ERR {err}" if err else ""))
    out["rss_before_index_mb"], out["rss_after_mb"] = rss0, d.rss_mb()
    return out


def main():
    a = parse()
    repos = [r.split("=", 1) for r in a.repo]
    home = tempfile.mkdtemp(prefix="glint-bench-")
    d = Glintd(a, home)
    d.start()
    res = {"glintd": "glintd " + subprocess.run([os.path.join(a.bin_dir, "glintd"), "--version"], capture_output=True, text=True).stdout.strip(), "when": time.strftime("%Y-%m-%d %H:%M"), "repos": []}
    try:
        m = Mcp(d, "bench", home)
        lst, _ = m.rpc("tools/list", {})
        tools = lst["result"]["tools"]
        tl = len(json.dumps(tools).encode())
        res["tools_list"] = {"tools": len(tools), "bytes": tl, "tokens": tl // 4,
                             "per_tool": {t["name"]: len(json.dumps(t).encode()) for t in tools}}
        print(f"tools/list: {len(tools)} tools, {tl} B (~{tl // 4} tokens)")
        res["rss_idle_mb"] = d.rss_mb()
        for name, root in repos:
            r = bench_repo(d, name, root, a.warm)
            if r:
                res["repos"].append(r)
        # Disk cache: restart glintd, time the first index call per repo again.
        d.stop()
        d.start()
        res["rss_restart_mb"] = d.rss_mb()
        for name, root in repos:
            m = Mcp(d, name, root)
            for r in res["repos"]:
                if r["repo"] != name:
                    continue
                for row in r["calls"]:
                    if row["tool"] in INDEX_TOOLS:
                        row["disk_ms"] = round(m.call(row["tool"], row["args"])[0], 1)
                        print(f"  {name:<12} {row['call']:<52} after restart {row['disk_ms']:>8.1f} ms")
        res["rss_after_restart_calls_mb"] = d.rss_mb()
        idx = os.path.join(home, "index")  # next to GLINT_DB
        res["index_disk_bytes"] = sum(os.path.getsize(os.path.join(p, f)) for p, _, fs in os.walk(idx) for f in fs) if os.path.isdir(idx) else 0
    finally:
        d.stop()
        shutil.rmtree(home, ignore_errors=True)
    print(f"glintd RSS: idle {res['rss_idle_mb']} MB; " + ", ".join(f"after {r['repo']} {r['rss_after_mb']} MB" for r in res["repos"])
          + f"; index on disk {res['index_disk_bytes'] // 1024} KB")
    if a.real:
        res["real"] = real(a, res)
    if a.out:
        json.dump(redact(res, {x for x in a.private.split(",") if x}), open(a.out, "w"), indent=1)


def redact(res, private):
    """Answers' text never goes to --out; private repos keep no file or symbol names either."""
    for r in res["repos"]:
        hide = r["repo"] in private
        if hide:
            r["sample"] = [f"<file {i + 1}>" for i in range(len(r["sample"]))]
        for c in r["calls"]:
            c.pop("text", None)
            if hide:
                c["args"] = {k: (v if k in ("depth", "level", "timeout_s", "lookback_s", "no_errors") or v in ("main", "new") else f"<{k}>")
                             for k, v in c["args"].items()}
                c["call"] = label(c["tool"], c["args"])
    for row in res.get("real", []):
        if row["repo"] in private:
            row["call"] = re.sub(r"(symbol|file)=(?!main\b)[^&]+", r"\1=<\1>", row["call"])
    return res


def real(a, res):
    """GETs only: the owner's glintd and its warm index, never written to."""
    import urllib.parse
    rows = []
    for r in res["repos"]:
        name = r["repo"]
        f = r["sample"][0]
        sym = next((c["args"]["symbol"] for c in r["calls"] if c["args"].get("symbol")), "main")
        for path, q in (("/v1/fragile", {}), ("/v1/codemap", {}), ("/v1/graph", {"symbol": sym}),
                        ("/v1/graph", {"symbol": "main", "depth": 2}), ("/v1/graph", {"file": f})):
            url = f"{a.real}{path}?" + urllib.parse.urlencode({"project": name, **q})
            ts, size = [], 0
            for _ in range(1 + a.warm):
                t = time.perf_counter()
                try:
                    with urllib.request.urlopen(urllib.request.Request(url, headers={"x-glint": "1"}), timeout=120) as resp:
                        size = len(json.loads(resp.read()).get("text", "").encode())
                except Exception as e:
                    size = f"error: {e}"
                ts.append((time.perf_counter() - t) * 1000)
            row = {"repo": name, "call": path + "?" + urllib.parse.urlencode(q), "first_ms": round(ts[0], 1),
                   "warm_ms": round(statistics.median(ts[1:]), 1), "text_bytes": size}
            rows.append(row)
            print(f"  real {name:<12} {row['call']:<40} first {row['first_ms']:>8.1f} ms  warm {row['warm_ms']:>7.1f} ms  {size} B")
    return rows


if __name__ == "__main__":
    main()
