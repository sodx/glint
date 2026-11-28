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
import json
import os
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
PLUS = {"hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": HOOK + " >/dev/null", "timeout": 5}]}],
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
     "clear": clear}.get(cmd, lambda: print(__doc__))()
