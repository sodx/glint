# QA on a clean Mac

Prompts for a tester's coding agent after a fresh install of a Glint release. Run them in order,
each in a new agent session, in an empty folder (for example `~/glint-qa`). The tester does the
steps marked "by hand"; the agent never installs or uninstalls Glint itself.

## 0. By hand

1. If Glint was installed before: click the spark, **Uninstall Glint…**, move Glint.app to the
   Trash, delete `~/.glint`.
2. Install the DMG, open Glint, allow it in Privacy & Security.
3. On "Set up this Mac for Glint?" click **Set up**. Open a new terminal, start a new agent session.

## 1. Setup and doctor

```text
Check the Glint install on this Mac. Do not change any settings and do not reinstall anything.
1. Run `glint doctor` and show every line. For each line that is not a check mark, say why.
2. Run these and tell me whether each value appeared in Glint (use glint_runs, or
   curl -s 'http://127.0.0.1:23600/v1/runs?limit=5'):
   python3 -c 'glint({"qa": "python"})'
   node -e 'glint({ qa: "node" })'
   echo '<?php glint(["qa" => "php"]);' > /tmp/qa.php && php /tmp/qa.php
3. List the Glint MCP tools you have in this session. If you have none, say so first: that is a bug.
Report: a table of what works and what does not, with the exact error text.
```

## 2. MCP and hooks

```text
Test how Glint helps you debug. Work only in this folder.
1. Write crash.py with a function total(items) that sums item["price"], and call it with a list
   where one item has no "price". Run it once.
2. Without reading the traceback from the terminal, use glint_last_error and tell me: the file and
   line, the values of the local variables in the failing frame, and which item was bad.
3. Did a Glint hook tell you about the failure on its own after the command? Quote what it said.
4. Fix the bug, run it again, and confirm with glint_problems that nothing new failed.
5. Do the same with crash.mjs in Node (an undefined property read).
Report: each step, whether the Glint tool or hook answered, and how long it took.
```

## 3. glint run and tests

```text
Check `glint run` with a test command. Work only in this folder.
1. Make a small pytest file with two passing tests; one of them calls code that logs an error
   on purpose with logging.error. Run: glint run -- python3 -m pytest -q
   Expected: exit status 0, and the summary says the failure is expected in tests.
2. Make one test fail for real. Run it the same way.
   Expected: non-zero exit, and glint_last_error shows the failing test with values.
3. Run a script that crashes: glint run --timeout 10 -- node -e 'setTimeout(()=>{throw new Error("qa")},10)'
   Expected: exit status 1 and the error in the summary.
Report: the exit status and the last 5 lines of output of each run, and whether they match.
```

## 4. The window (by hand)

- Problems, Runs, Code and Agents open; Agents lists this session's tool calls.
- In the ⋯ menu, **Report a problem** saves a report to Downloads and opens a new GitHub issue
  with the version filled in. Don't submit it unless there is a real problem.
- Runs from `python3 -c` and `node -e` are named "python -c" and "node -e".
- Settings > This Mac shows a check mark on every part. If a part is missing, a line above every
  section says so, with **Set up this Mac** and **Not now**.

## 5. Update (when the next version is out)

After **Update and restart**, run `glint doctor` again: the version is the new one, and the
agents that had Glint before still have it, with hooks.
