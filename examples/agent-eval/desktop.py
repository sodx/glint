"""The A/B experiment with Claude Desktop sessions as the agent under test.

run.py drives headless `claude -p`; where that cannot log in (or to test the real setup a user
has), the agent can instead be a Claude Desktop session started in a prepared folder:

    python3 examples/agent-eval/desktop.py prep py-worker glint 1    # prints the folder and prompt
    ... start a session in that folder with the prompt only ...
    python3 examples/agent-eval/desktop.py check <folder>            # runs the task's check
    python3 examples/agent-eval/desktop.py stats <folder>            # what glintd's agent log saw
    python3 examples/agent-eval/desktop.py clear                     # forget every glint-eval-* project

Folders live under /private/tmp/glint-eval (outside any folder with a CLAUDE.md), each its own git
repository, so Glint names its project after it: glint-eval-<task>-<arm>-<n>.

- glint arm: nothing added. The session gets the user's own setup: the glint MCP server, the Claude
  Code hooks, glint() in the programs, the user's real glintd.
- glintplus arm: the glint arm plus this checkout's `glint hook` on PostToolUse (see PLUS).
- plain arm: .claude/settings.json with "disableAllHooks": true and every glint tool denied. Note
  that this also turns off the user's other hooks; the transcript must be checked for any glint
  tool call or hook context. The programs still report to glintd (no agent reads it).

`clear` posts /v1/projects/<name>/clear for glint-eval-* projects only, and prints what it removed.
"""
import collections
import json
import os
import re
import shutil
import subprocess
import sys
import urllib.parse
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
BASE = "/private/tmp/glint-eval"
URL = os.environ.get("GLINT_URL", "http://127.0.0.1:23600")
PLAIN = {"disableAllHooks": True, "permissions": {"deny": ["mcp__glint"]}}
# glintplus: the user's setup plus the `glint hook` of this checkout for PostToolUse (built and
# copied to BASE/bin/glint), with its own HOME so its state files stay out of ~/.glint. Its
# SessionStart run only sets the mark the PostToolUse report counts from.
HOOK = f"HOME={BASE}/.hookhome {BASE}/bin/glint hook"
# Its programs also load this checkout's Node shim (copied to BASE/sdk/js), which sends what is
# queued when a server is stopped by a signal.
PLUS = {"env": {"NODE_OPTIONS": f"--import=file://{BASE}/sdk/js/global.mjs"},
        "hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": HOOK + " >/dev/null", "timeout": 5}]}],
                  "PostToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": HOOK, "timeout": 5}]}]}}


def req(path, body=None):
    data = None if body is None else json.dumps(body).encode()
    r = urllib.request.Request(URL + path, data=data, headers={"x-glint": "1", "content-type": "application/json"})
    with urllib.request.urlopen(r, timeout=30) as resp:
        return json.loads(resp.read() or b"null")


def task(name):
    t = json.load(open(os.path.join(HERE, "tasks", name, "task.json")))
    t["name"], t["dir"] = name, os.path.join(HERE, "tasks", name)
    return t


def prep(name, arm, n):
    t = task(name)
    work = os.path.join(BASE, f"glint-eval-{name}-{arm}-{n}")
    if os.path.exists(work):
        shutil.rmtree(work)
    shutil.copytree(t["dir"], work, ignore=shutil.ignore_patterns("task.json"))
    git = lambda *a: subprocess.run(["git", *a], cwd=work, check=True, capture_output=True)
    git("init", "-q")
    git("add", "-A")
    git("-c", "user.name=eval", "-c", "user.email=eval@localhost", "commit", "-qm", "task")
    if arm in ("plain", "glintplus"):
        os.makedirs(os.path.join(work, ".claude"))
        json.dump(PLAIN if arm == "plain" else PLUS, open(os.path.join(work, ".claude", "settings.json"), "w"), indent=2)
        with open(os.path.join(work, ".git", "info", "exclude"), "a") as f:
            f.write(".claude/\n")
    print(json.dumps({"folder": work, "project": os.path.basename(work), "prompt": t["prompt"]}))


def check(work):
    name = os.path.basename(work).removeprefix("glint-eval-").rsplit("-", 2)[0]
    t = task(name)
    p = subprocess.run(t["check"], cwd=work, env=dict(os.environ, GLINT_ENABLED="0"), capture_output=True, text=True, timeout=120)
    diff = subprocess.run(["git", "diff", "--stat"], cwd=work, capture_output=True, text=True).stdout.strip().splitlines()
    print(json.dumps({"folder": work, "pass": p.returncode == 0, "output": (p.stdout + p.stderr).strip()[-300:],
                      "changed": diff[-1] if diff else "nothing"}))


def stats(work):
    project = os.path.basename(work)
    st = req(f"/v1/agents/stats?days=1&project={urllib.parse.quote(project)}")
    print(json.dumps({"project": project, **{k: st.get("totals", {}).get(k) for k in ("calls", "tools", "hook_context", "stop_guard", "failures", "read", "read_in_time", "median_read_s")}}))


APP_TOOLS = ("mcp__ccd_", "ToolSearch")  # the desktop app's own bookkeeping, not work on the task


def transcript(work):
    d = os.path.expanduser("~/.claude/projects/" + re.sub(r"[^A-Za-z0-9]", "-", os.path.realpath(work)))
    files = sorted((os.path.join(d, f) for f in os.listdir(d) if f.endswith(".jsonl")), key=os.path.getmtime) if os.path.isdir(d) else []
    return files[-1] if files else None


def collect_one(work):
    """What the session did, read from its Claude Code transcript (read only)."""
    path = transcript(work)
    if not path:
        return None
    seen, tools, ts, model = set(), [], [], None
    tok = dict.fromkeys(("input", "cache_write", "cache_read", "output"), 0)
    glint_ctx, mcp_glint = collections.Counter(), False
    for line in open(path, errors="replace"):
        try:
            m = json.loads(line)
        except json.JSONDecodeError:
            continue
        if m.get("timestamp") and m.get("type") in ("assistant", "user"):
            ts.append(m["timestamp"])
        a = m.get("attachment") if isinstance(m.get("attachment"), dict) else {}
        if a.get("type") == "hook_additional_context" and any("Glint" in c for c in a.get("content", []) if isinstance(c, str)):
            glint_ctx[a.get("hookEvent", "?")] += 1
        if a.get("type") == "mcp_instructions_delta" and "glint" in a.get("addedNames", []):
            mcp_glint = True
        if m.get("type") != "assistant":
            continue
        msg = m.get("message") or {}
        model = msg.get("model") or model
        if msg.get("id") not in seen:
            seen.add(msg.get("id"))
            u = msg.get("usage") or {}
            tok["input"] += u.get("input_tokens", 0)
            tok["cache_write"] += u.get("cache_creation_input_tokens", 0)
            tok["cache_read"] += u.get("cache_read_input_tokens", 0)
            tok["output"] += u.get("output_tokens", 0)
        for c in msg.get("content") or []:
            if isinstance(c, dict) and c.get("type") == "tool_use" and c.get("id") not in seen:
                seen.add(c.get("id"))
                tools.append(c["name"])
    work_tools = [t.replace("mcp__glint__", "glint:") for t in tools if not t.startswith(APP_TOOLS)]
    first = lambda pred: next((i + 1 for i, t in enumerate(work_tools) if pred(t)), None)
    secs = None
    if len(ts) > 1:
        import datetime
        f = lambda t: datetime.datetime.fromisoformat(t.replace("Z", "+00:00"))
        secs = round((f(max(ts)) - f(min(ts))).total_seconds())
    return {"model": model, "api_calls": len(seen) - len(tools), "tool_calls": len(work_tools), "tools": dict(collections.Counter(work_tools)),
            "glint_calls": sum(t.startswith("glint:") for t in work_tools), "first_glint": first(lambda t: t.startswith("glint:")),
            "first_run": first(lambda t: t == "Bash"), "tokens": tok, "seconds": secs, "glint_context": dict(glint_ctx),
            "glint_mcp_instructions": mcp_glint, "transcript": path}


def collect(out=None):
    rows = []
    for name in sorted(os.listdir(BASE)):
        work = os.path.join(BASE, name)
        m = re.match(r"glint-eval-(.+)-(glint|plain|glintplus)-(\d+)$", name)
        if not m or not os.path.isdir(work):
            continue
        r = collect_one(work)
        if not r:
            continue
        t = task(m.group(1))
        p = subprocess.run(t["check"], cwd=work, env=dict(os.environ, GLINT_ENABLED="0"), capture_output=True, text=True, timeout=120)
        subprocess.run(["git", "clean", "-fdq", "-e", ".claude"], cwd=work)
        rows.append({"task": m.group(1), "arm": m.group(2), "rep": int(m.group(3)), "pass": p.returncode == 0, **r})
    for r in rows:
        print(f"{r['task']:<12}{r['arm']:<10}{r['rep']}  {'PASS' if r['pass'] else 'FAIL'}  {r['tool_calls']:>3} tools  glint {r['glint_calls']}"
              f"  {r['seconds']}s  out {r['tokens']['output']}  ctx {r['glint_context']}  mcp-instr {r['glint_mcp_instructions']}  {r['model']}")
    if out:
        with open(out, "w") as f:
            for r in rows:
                f.write(json.dumps({k: v for k, v in r.items() if k != "transcript"}) + "\n")


def clear():
    d = req("/v1/projects")
    names = [p["project"] for p in (d.get("projects", d) if isinstance(d, dict) else d) if str(p.get("project", "")).startswith("glint-eval-")]
    for n in names:
        req(f"/v1/projects/{urllib.parse.quote(n)}/clear", {})
        print(f"cleared {n}")
    if not names:
        print("no glint-eval-* projects")


if __name__ == "__main__":
    cmd, *rest = sys.argv[1:] or ["help"]
    {"prep": lambda: prep(rest[0], rest[1], rest[2]), "check": lambda: check(rest[0]), "stats": lambda: stats(rest[0]),
     "clear": clear, "collect": lambda: collect(rest[0] if rest else None)}.get(cmd, lambda: print(__doc__))()
