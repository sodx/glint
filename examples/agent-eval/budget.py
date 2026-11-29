"""Round 5: a fixed budget for the agent under test, the same in every arm (a PreToolUse hook).

Counts the session's work tool calls (not the desktop app's own mcp__ccd_* tools or ToolSearch).
Past BUDGET_CALLS calls, or BUDGET_SECONDS after the first one, every further call is refused
(exit 2) with a message telling the agent to stop and report. State: BUDGET_DIR/<session>.json.
"""
import json
import os
import sys
import time

APP = ("mcp__ccd_", "ToolSearch")


def main():
    try:
        ev = json.load(sys.stdin)
    except Exception:
        return 0
    tool = ev.get("tool_name") or ""
    if tool.startswith(APP):
        return 0
    calls, secs = int(os.environ.get("BUDGET_CALLS", 20)), int(os.environ.get("BUDGET_SECONDS", 480))
    d = os.environ.get("BUDGET_DIR", "/tmp")
    os.makedirs(d, exist_ok=True)
    path = os.path.join(d, f"{ev.get('session_id', 'none')}.json")
    try:
        st = json.load(open(path))
    except Exception:
        st = {"n": 0, "t0": time.time(), "refused": 0}
    st["n"] += 1
    over = st["n"] > calls or time.time() - st["t0"] > secs
    if over:
        st["refused"] += 1
    json.dump(st, open(path, "w"))
    if over:
        print(f"Budget used up ({calls} tool calls or {secs // 60} minutes). Do not call any more tools: "
              "reply now with what you found and what you changed.", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
