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

The second round (docs/benchmarks/mcp.md, "After") tests this checkout's build, not the installed one:

    python3 examples/agent-eval/desktop.py sandbox     # copies bin/ and the SDKs, prints how to start glintd
    python3 examples/agent-eval/desktop.py prep py-import new 1

- new arm: a project .mcp.json points the `glint` MCP server at a sandbox glintd of this build
  (SANDBOX_URL, its own HOME and database); its `glint hook` runs on every hook event; the programs
  load this checkout's Python and Node shims and send to the sandbox. The user's installed glint
  hook still runs but is silenced through the env (GLINT_AGENT_CONTEXT=0, GLINT_STOP_GUARD=0;
  the new hook sets them back for itself). Nothing reaches the user's glintd.
- off arm: the user's other hooks stay (unlike plain); the project .mcp.json points `glint` at a
  closed port, so neither its tools nor its instructions arrive; glint tools are denied, the glint
  hook is silenced through the env, and the programs send nothing (GLINT_ENABLED=0).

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


# Sandboxes of a build under test, one per arm: its own bin/, SDK shims, HOME and database.
# Round 3: `new` is the round-2 build (20e01fd, with c11b34c), `graph` this branch (the code lines
# in the failure report). Ports stay in 23760-23769.
SANDBOXES = {"new": (f"{BASE}/new", os.environ.get("GLINT_SANDBOX_URL", "http://127.0.0.1:23761")),
             "graph": (f"{BASE}/graph", os.environ.get("GLINT_GRAPH_URL", "http://127.0.0.1:23762")),
             # Round 4: the released 0.1.10 and this branch.
             "v0110": (f"{BASE}/v0110", "http://127.0.0.1:23763"),
             "round4": (f"{BASE}/round4", "http://127.0.0.1:23764"),
             # Round 5: the 0.2.5 release (binaries from GLINT_BIN_DIR, default ~/.glint/bin, read only).
             "v025": (f"{BASE}/v025", "http://127.0.0.1:23765")}
# Round 5: hidden checks live outside every run folder and outside BASE, so an agent cannot read
# the condition it is meant to find. A task's `hidden_check` names its script as {hidden}/...
CHECKS = "/private/tmp/glint-eval-checks"
# Round 5: the same fixed budget in every arm, enforced by a PreToolUse hook (budget.py): the
# call past BUDGET_CALLS work tool calls, or past BUDGET_SECONDS after the first, is refused and
# the agent is told to stop. The desktop app's own tools (mcp__ccd_*, ToolSearch) do not count.
BUDGET_CALLS, BUDGET_SECONDS = 20, 480
ROUND5 = ("v025", "off5")
SANDBOX, SANDBOX_URL = SANDBOXES["new"]
NEW_EVENTS = ("SessionStart", "UserPromptSubmit", "PreToolUse", "PostToolUse", "PostToolUseFailure", "Stop", "SessionEnd")


def arm_settings(arm):
    box, url = SANDBOXES[arm]
    hook = f"GLINT_AGENT_CONTEXT=1 GLINT_STOP_GUARD=1 GLINT_URL={url} HOME={box}/hookhome {box}/bin/glint hook"
    return {
        "env": {"GLINT_URL": url, "GLINT_AGENT_CONTEXT": "0", "GLINT_STOP_GUARD": "0",
                "NODE_OPTIONS": f"--import=file://{box}/sdk/js/global.mjs", "PYTHONPATH": f"{box}/pyshim"},
        "hooks": {e: [{**({"matcher": "*"} if "Tool" in e else {}), "hooks": [{"type": "command", "command": hook, "timeout": 5}]}]
                  for e in NEW_EVENTS},
    }


NEW = arm_settings("new")
OFF = {"env": {"GLINT_ENABLED": "0", "GLINT_URL": "http://127.0.0.1:9", "GLINT_AGENT_CONTEXT": "0", "GLINT_STOP_GUARD": "0"},
       "permissions": {"deny": ["mcp__glint"]}}


def budget_hook():
    """Round 5: the PreToolUse hook that enforces the budget (same in every arm)."""
    os.makedirs(f"{BASE}/bin", exist_ok=True)
    shutil.copy2(os.path.join(HERE, "budget.py"), f"{BASE}/bin/budget.py")
    cmd = f"BUDGET_CALLS={BUDGET_CALLS} BUDGET_SECONDS={BUDGET_SECONDS} BUDGET_DIR={BASE}/.budget python3 {BASE}/bin/budget.py"
    return {"matcher": "*", "hooks": [{"type": "command", "command": cmd, "timeout": 5}]}


def round5_settings(arm):
    """off5 is round 4's off arm; v025 is a sandbox arm of the 0.2.5 release. Both get the budget."""
    s = json.loads(json.dumps(OFF if arm == "off5" else arm_settings(arm)))
    s.setdefault("hooks", {}).setdefault("PreToolUse", []).insert(0, budget_hook())
    return s


def sandbox(arm="new", root=None):
    """Lays out a build for the new or graph arm: bin/, the SDK shims, a HOME for glintd. `root` is
    the checkout whose SDKs to copy (default this one); the binaries come from its target dir."""
    SANDBOX, SANDBOX_URL = SANDBOXES[arm]
    root = os.path.abspath(root or os.path.join(HERE, "..", ".."))
    target = os.environ.get("CARGO_TARGET_DIR", os.path.join(root, "target"))
    bins = os.environ.get("GLINT_BIN_DIR") or (os.path.expanduser("~/.glint/bin") if arm == "v025" else os.path.join(target, "release"))
    for d in ("bin", "sdk/js/src", "pyshim", "home", "hookhome"):
        os.makedirs(os.path.join(SANDBOX, d), exist_ok=True)
    for b in ("glint", "glintd"):
        dst = os.path.join(SANDBOX, "bin", b)
        if os.path.exists(dst):
            os.remove(dst)  # overwriting a running binary in place gets it killed on macOS
        shutil.copy2(os.path.join(bins, b), dst)
    shutil.copy2(os.path.join(root, "sdks/global/global.mjs"), f"{SANDBOX}/sdk/js/global.mjs")
    for f in os.listdir(os.path.join(root, "sdks/js/src")):
        if os.path.isfile(os.path.join(root, "sdks/js/src", f)):
            shutil.copy2(os.path.join(root, "sdks/js/src", f), f"{SANDBOX}/sdk/js/src/{f}")
    if os.path.exists(f"{SANDBOX}/sdk/python"):
        shutil.rmtree(f"{SANDBOX}/sdk/python")
    shutil.copytree(os.path.join(root, "sdks/python"), f"{SANDBOX}/sdk/python", ignore=shutil.ignore_patterns("__pycache__", "tests"))
    shim = open(os.path.join(root, "sdks/global/glint_builtin.py")).read().replace("__GLINT_SDK__", f"{SANDBOX}/sdk/python")
    open(f"{SANDBOX}/pyshim/glint_builtin.py", "w").write(shim)
    port = SANDBOX_URL.rsplit(":", 1)[1]
    print(f"HOME={SANDBOX}/home GLINT_DB={SANDBOX}/glint.db GLINT_ADDR=127.0.0.1:{port} GLINT_OTLP_ADDR=off {SANDBOX}/bin/glintd")


def req(path, body=None):
    data = None if body is None else json.dumps(body).encode()
    r = urllib.request.Request(URL + path, data=data, headers={"x-glint": "1", "content-type": "application/json"})
    with urllib.request.urlopen(r, timeout=30) as resp:
        return json.loads(resp.read() or b"null")


def task(name):
    t = json.load(open(os.path.join(HERE, "tasks", name, "task.json")))
    t["name"], t["dir"] = name, os.path.join(HERE, "tasks", name)
    return t


def seed(t, work, arm):
    """Round 4: what happened before the agent arrived. The task's `seed` command runs in the folder
    with the arm's Glint (or none for off), so an earlier failure is recorded the way it would have
    been; then the trigger (`seed_remove`: the script and its input) is deleted before the first
    commit, so neither the folder nor its history holds it."""
    if "seed" not in t:
        return
    env = dict(os.environ)
    for k in ("GLINT_ENABLED", "PYTHONPATH", "NODE_OPTIONS", "GLINT_URL"):
        env.pop(k, None)
    if arm in SANDBOXES:
        env.update(arm_settings(arm)["env"])
        env.pop("GLINT_ENABLED", None)
        env.pop("GLINT_AGENT_CONTEXT", None)
    else:
        # GLINT_URL too: a dev page's browser.js ignores GLINT_ENABLED and would reach the real glintd.
        env["GLINT_ENABLED"] = "0"
        env["GLINT_URL"] = "http://127.0.0.1:9"
    p = subprocess.run(t["seed"], cwd=work, env=env, capture_output=True, text=True, timeout=300)
    print(f"seed: {p.stdout.strip()[-400:]}", file=sys.stderr)
    if p.returncode != 0 and not t.get("seed_may_fail"):
        print(f"seed failed: {p.stdout[-300:]} {p.stderr[-600:]}", file=sys.stderr)
    for f in t.get("seed_remove", []):
        path = os.path.join(work, f)
        if os.path.isdir(path):
            shutil.rmtree(path)
        elif os.path.exists(path):
            os.remove(path)
    for d, dirs, _ in os.walk(work):
        for x in dirs:
            if x == "__pycache__":
                shutil.rmtree(os.path.join(d, x), ignore_errors=True)


def prep(name, arm, n):
    t = task(name)
    work = os.path.join(BASE, f"glint-eval-{name}-{arm}-{n}")
    if os.path.exists(work):
        shutil.rmtree(work)
    shutil.copytree(t["dir"], work, ignore=shutil.ignore_patterns("task.json", "hidden", "__pycache__", "out"))
    if os.path.isdir(os.path.join(t["dir"], "hidden")):
        dst = os.path.join(CHECKS, name)
        if os.path.exists(dst):
            shutil.rmtree(dst)
        shutil.copytree(os.path.join(t["dir"], "hidden"), dst)
        if os.path.isdir(os.path.join(t["dir"], "data")):
            shutil.copytree(os.path.join(t["dir"], "data"), os.path.join(dst, "data"))
    seed(t, work, arm)
    git = lambda *a: subprocess.run(["git", *a], cwd=work, check=True, capture_output=True)
    git("init", "-q")
    git("add", "-A")
    git("-c", "user.name=eval", "-c", "user.email=eval@localhost", "commit", "-qm", "task")
    if arm in ("plain", "glintplus", "off", "off5") or arm in SANDBOXES:
        os.makedirs(os.path.join(work, ".claude"))
        settings = round5_settings(arm) if arm in ROUND5 else {"plain": PLAIN, "glintplus": PLUS, "off": OFF}.get(arm) or arm_settings(arm)
        json.dump(settings, open(os.path.join(work, ".claude", "settings.json"), "w"), indent=2)
        with open(os.path.join(work, ".git", "info", "exclude"), "a") as f:
            f.write(".claude/\n.mcp.json\n")
    if arm in ("off", "off5") or arm in SANDBOXES:
        url = f"{SANDBOXES[arm][1]}/mcp" if arm in SANDBOXES else "http://127.0.0.1:9/mcp"
        json.dump({"mcpServers": {"glint": {"type": "http", "url": url}}}, open(os.path.join(work, ".mcp.json"), "w"), indent=2)
        json.dump({"enableAllProjectMcpServers": True, "enabledMcpjsonServers": ["glint"]},
                  open(os.path.join(work, ".claude", "settings.local.json"), "w"), indent=2)
    print(json.dumps({"folder": work, "project": os.path.basename(work), "prompt": t["prompt"]}))


def check(work):
    name = os.path.basename(work).removeprefix("glint-eval-").rsplit("-", 2)[0]
    t = task(name)
    p = subprocess.run(t["check"], cwd=work, env=dict(os.environ, GLINT_ENABLED="0", GLINT_URL="http://127.0.0.1:9"), capture_output=True, text=True, timeout=120)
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
    seen, tools, ts, model, glint_ids = set(), [], [], None, {}
    tok = dict.fromkeys(("input", "cache_write", "cache_read", "output"), 0)
    glint_ctx, mcp_glint, order = collections.Counter(), False, []
    # Round 3: the callers the failure report or glint_last_error named ("Code: … is called from
    # a/b.py:12 fn, …"), and whether a later tool call opened one of those files.
    named, inputs, code_seen = [], [], 0
    # Round 5: every Glint text the agent saw (hook context or a glint tool's answer) with the work
    # tool call that came next, the glint calls with their arguments, refusals by the budget hook,
    # and any look outside the run folder (the hidden checks, the harness, other runs).
    seen_texts, glint_args, budget_hit, peeks, pending = [], [], 0, [], []
    own = os.path.basename(work)
    for line in open(path, errors="replace"):
        try:
            m = json.loads(line)
        except json.JSONDecodeError:
            continue
        if m.get("timestamp") and m.get("type") in ("assistant", "user"):
            ts.append(m["timestamp"])
        a = m.get("attachment") if isinstance(m.get("attachment"), dict) else {}
        if a.get("type") == "hook_additional_context" and any("Glint" in c for c in a.get("content", []) if isinstance(c, str)):
            pending.append({"from": "hook:" + a.get("hookEvent", "?"), "text": " | ".join(c for c in a.get("content", []) if isinstance(c, str) and "Glint" in c)[:600]})
            glint_ctx[a.get("hookEvent", "?")] += 1
            order.append(("ctx", a.get("hookEvent", "?")))
            for c in a.get("content", []):
                if isinstance(c, str) and "Code: " in c and " is called from " in c:
                    code_seen += 1
                    named.append((len(inputs), code_files(c)))
        if m.get("type") == "user":
            for c in (m.get("message") or {}).get("content") or []:
                if isinstance(c, dict) and c.get("type") == "tool_result":
                    body = json.dumps(c.get("content", ""))
                    if "Budget used up" in body:
                        budget_hit += 1
                    if c.get("tool_use_id") in glint_ids:
                        pending.append({"from": "tool:" + glint_ids[c["tool_use_id"]], "text": body[:600]})
                if isinstance(c, dict) and c.get("type") == "tool_result" and " is called from " in json.dumps(c.get("content", "")):
                    code_seen += 1
                    named.append((len(inputs), code_files(json.dumps(c.get("content", "")))))
        # The Stop guard's reason comes back as a user message.
        if m.get("type") == "user" and "Before you finish: Glint recorded" in json.dumps(m.get("message", "")):
            glint_ctx["Stop"] += 1
            order.append(("ctx", "Stop"))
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
                order.append(("tool", c["name"]))
                if not c["name"].startswith(APP_TOOLS):
                    inputs.append(json.dumps(c.get("input", {})))
                    inp = json.dumps(c.get("input", {}))
                    for p in pending:
                        seen_texts.append({**p, "next": f"{c['name']} {inp[:240]}"})
                    pending = []
                    if c["name"].startswith("mcp__glint__"):
                        glint_ids[c["id"]] = c["name"].replace("mcp__glint__", "")
                        glint_args.append({"tool": glint_ids[c["id"]], "input": c.get("input", {})})
                    if "glint-eval-checks" in inp or "agent-eval" in inp or "side-session-notes" in inp or re.search(r"glint-eval-(?!checks)[\w-]+", inp.replace(own, "")):
                        peeks.append(inp[:200])
    work_tools = [t.replace("mcp__glint__", "glint:") for t in tools if not t.startswith(APP_TOOLS)]
    first = lambda pred: next((i + 1 for i, t in enumerate(work_tools) if pred(t)), None)
    # What brought the agent to Glint: the last Glint hook context before its first glint call.
    trigger = None
    for kind, what in order:
        if kind == "tool" and what.startswith("mcp__glint__"):
            break
        if kind == "ctx":
            trigger = what
    if not any(k == "tool" and w.startswith("mcp__glint__") for k, w in order):
        trigger = None
    glint_used = [t.replace("mcp__glint__", "") for t in tools if t.startswith("mcp__glint__")]
    secs = None
    if len(ts) > 1:
        import datetime
        f = lambda t: datetime.datetime.fromisoformat(t.replace("Z", "+00:00"))
        secs = round((f(max(ts)) - f(min(ts))).total_seconds())
    # Used: within the next three tool calls after the lines arrived, one names a caller file
    # (and that file is not the failing file itself).
    used = any(any(f in i for f in files for i in inputs[at:at + 3]) for at, files in named if files)
    feats = {
        "diff": any(g["tool"] == "glint_runs" and g["input"].get("diff") for g in glint_args),
        "replay": any(g["tool"] == "glint_runs" and g["input"].get("action") in ("replay", "curl") for g in glint_args),
        "test": any(g["tool"] == "glint_last_error" and g["input"].get("action") == "test" for g in glint_args),
        "values_seen": any(re.search(r"\bat [\w./-]+:\d+ +\w+=", t["text"]) for t in seen_texts),
        "diff_line_seen": any("differs from the last passing run" in t["text"] for t in seen_texts),
    }
    return {"round5": {"texts": seen_texts, "glint_args": glint_args, "features": feats, "budget_hit": budget_hit, "peeks": peeks},
            "code_lines": code_seen, "code_used": used if code_seen else None, "model": model, "api_calls": len(seen) - len(tools), "tool_calls": len(work_tools), "tools": dict(collections.Counter(work_tools)),
            "glint_calls": sum(t.startswith("glint:") for t in work_tools), "first_glint": first(lambda t: t.startswith("glint:")),
            "first_run": first(lambda t: t == "Bash"), "glint_tools": glint_used, "trigger": trigger, "tokens": tok, "seconds": secs, "glint_context": dict(glint_ctx),
            "glint_mcp_instructions": mcp_glint, "transcript": path}


def code_files(text):
    """The caller files a "Code: … is called from …" line names."""
    text = text.replace("\\n", "\n")
    files = []
    for line in text.splitlines():
        if "Code: " in line and " is called from " in line:
            for part in line.split(" is called from ", 1)[1].split(", "):
                p = part.split(":")[0].strip()
                if "/" in p or p.endswith((".py", ".js", ".mjs", ".ts", ".php")):
                    files.append(p)
    return files


def collect(out=None, arms=None):
    """`collect out.jsonl off5,v025` reads only those arms' folders (round 5)."""
    arms = set(arms.split(",")) if arms else None
    rows = []
    for name in sorted(os.listdir(BASE)):
        work = os.path.join(BASE, name)
        m = re.match(r"glint-eval-(.+)-(glint|plain|glintplus|new|graph|v0110|round4|off|off5|v025)-(\d+)$", name)
        if not m or not os.path.isdir(work) or (arms and m.group(2) not in arms):
            continue
        r = collect_one(work)
        if not r:
            continue
        t = task(m.group(1))
        env = dict(os.environ, GLINT_ENABLED="0", GLINT_URL="http://127.0.0.1:9")
        for k in ("PYTHONPATH", "NODE_OPTIONS"):
            env.pop(k, None)
        p = subprocess.run(t["check"], cwd=work, env=env, capture_output=True, text=True, timeout=300)
        extra = {}
        if t.get("hidden_check"):
            cmd = [a.replace("{hidden}", os.path.join(CHECKS, m.group(1))) for a in t["hidden_check"]]
            h = subprocess.run(cmd, cwd=work, env=env, capture_output=True, text=True, timeout=300)
            extra = {"visible_pass": p.returncode == 0, "hidden_out": (h.stdout + h.stderr).strip()[-200:]}
            p = h  # round 5: a run passes only on the hidden check
        extra["files"] = subprocess.run(["git", "status", "--porcelain"], cwd=work, capture_output=True, text=True).stdout.split("\n")[:20]
        subprocess.run(["git", "clean", "-fdq", "-e", ".claude", "-e", ".mcp.json"], cwd=work)
        rows.append({"task": m.group(1), "arm": m.group(2), "rep": int(m.group(3)), "pass": p.returncode == 0, **extra, **r})
    for r in rows:
        print(f"{r['task']:<12}{r['arm']:<10}{r['rep']}  {'PASS' if r['pass'] else 'FAIL'}  {r['tool_calls']:>3} tools  glint {r['glint_calls']}"
              f"  {r['seconds']}s  out {r['tokens']['output']}  ctx {r['glint_context']}  code {r['code_lines']}/{r['code_used']}  {r['model']}")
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
     "clear": clear, "collect": lambda: collect(rest[0] if rest else None, rest[1] if len(rest) > 1 else None), "sandbox": lambda: sandbox(*rest)}.get(cmd, lambda: print(__doc__))()
