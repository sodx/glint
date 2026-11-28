# Does Glint's MCP reach Claude Code, help it debug, and how fast is it?

Measured 2026-11-28 against glintd 0.1.9 (this branch for the "after" numbers), Claude Code
2.1.317 in Claude Desktop, models `claude-haiku-5-5` and `claude-sonnet-5-5`.

## After: round 2 (same day, branch `claude/mcp-adoption-755ba3`)

Round 1 (below) found that Claude saw Glint and never used it. Round 2 changed what Claude sees,
closed four recording gaps, added two tasks that need runtime evidence, and ran the A/B again.

### Answers first

- **Does Claude use Glint now? Yes, at the moment something fails.** Glint shaped the fix in
  4 of 5 runs with Glint, against 0 of 5 in round 1. In three of them the agent made glint MCP
  calls (4 calls in all: `glint_last_error` twice, `glint_problems`, `glint_events`). In the
  fourth (py-import) it made no call but went straight to the failing row that the PostToolUse
  report named. The fifth (py-flaky) never ran into a failure, so Glint had nothing to say.
  What brought Claude to Glint was the report after its own failing command, not the tool
  descriptions or the session-start text.
- **Does it help? Not measurably on these tasks.** All 10 runs passed in both arms. With Glint
  the runs were slower:
  - median 34 s against 24 s;
  - median 8 tool calls against 6;
  - 12.5k output tokens against 8.4k in all.

  Most of the extra cost came from a Stop-guard false alarm: 4 of 5 Glint agents were sent back
  after they had already fixed the bug. That is now fixed (below) but not yet re-measured.
  Where Glint did shorten the path:
  - **py-import:** the agent never opened the log file.
  - **node-shop:** the agent saw `TypeError … shipping.mjs:12`, which the check shows only as
    "HTTP 500".
- **The fixed cost per session is lower.** Over round 1:
  - **Tool list:** 14.8 KB to 8.2 KB (about 2k tokens instead of 3.7k).
  - **MCP instructions:** 1.8k to 1.0k characters.
  - **Session-start text:** about 760 to 343 characters.

  Measured per session, the prompt with Glint was 0.3–4.4k tokens larger than without, against
  about 5k in round 1. Part of that remainder is the installed 0.1.9 hook's old intro, which the
  test setup could not remove (see Caveats).

### What changed

1. **10 MCP tools instead of 20.** Nothing was lost; folded tools take an argument instead:
   - `glint_events id=` reads one event in full;
   - `glint_wait_for expect=` runs the check;
   - `glint_fragile tree=` shows the code map;
   - `glint_pauses id=` resumes a program;
   - `glint_show` also annotates an event (`id`, `note`) or clears the view (`clear`);
   - `glint_llm action=` covers LLM calls and the eval actions.

   Every description starts with "Call this …", saying when to use it. The old names still
   answer, unlisted. A test keeps the list under 8.5 KB.
2. **Hooks speak at the moment of failure.**
   - **Session start:** two sentences.
   - **After each Bash command (PostToolUse):** one line per distinct failure, then the tool
     to call. A request's 500 is folded into the exception behind it, and a logged Python
     error shows its log message:

     ```
     Glint: a program in glint-eval-node-shop-new-1 failed while that command ran:
     - TypeError: Cannot read properties of undefined (reading 'base') at …/services/shipping.mjs:12 (…)
     Its output may not show this. Call glint_last_error for the stack, the values and what ran before it.
     ```
3. **The four gaps from round 1 are closed.**
   - **PHP router scripts:** `glint php-serve` runs `php -S` through a wrapper router that
     loads Glint first. `glint doctor` names a project script that uses a router script.
   - **Python logged errors:** the global shim watches `logging`. Outside framework requests,
     ERROR records are recorded; with `exc_info` they become `core.exception` labelled
     `logged`. Nothing is imported below ERROR.
   - **Startup polling:** a request refused by this machine is now a warning, not a failure
     (`refused: true`; Node fetch, requests, httpx).
   - **Other worktrees:** every hook leaves out failures from another git checkout of the same
     repository.
4. **The Stop guard trusts a clean rerun.**
   - A later passing run of the same program clears a failure, wherever the fix went.
   - A Bash command that records no failure, run after the last change to the working tree,
     clears failures older than that change.
   - Both came out of these runs; the second (`c11b34c`) was written after them.

### Method

Same harness as round 1 (`examples/agent-eval/desktop.py`), with two new arms:

- **`new`:** the agent talks to a sandbox glintd built from this branch, on port 23761 with
  its own HOME and database. The pieces that point there:
  - a project `.mcp.json` with the `glint` MCP server;
  - this branch's `glint hook` on every hook event;
  - this branch's Python and Node shims, through `PYTHONPATH` and `NODE_OPTIONS`.

  Nothing went to the owner's glintd.
- **`off`:** the owner's other hooks stay, unlike round 1's plain arm. The `glint` MCP server
  is pointed at a closed port, so neither its tools nor its instructions arrive. Glint tools
  are denied, and the programs send nothing.

Tasks, one run per arm:

- **Haiku** (simple): py-billing and php-shop.
- **Sonnet** (harder): node-shop, and two new tasks where the code alone does not show the
  cause:
  - **`py-import`:** 6 of 2000 CSV rows use a narrow no-break space (U+202F) as thousands
    separator. The job logs each error to a file and carries on.
  - **`py-flaky`:** a `set()` loses the routing table's preference order. Depending on
    Python's hash seed, a `KeyError` appears in another module (stock), and only in some runs.
    The check runs 10 seeds and rejects fallback warehouses.

Rows: [`data/agent-runs-after.jsonl`](data/agent-runs-after.jsonl).

### Results

| Task | Model | With Glint: pass, tools, s, out tokens | Without | glint calls | What brought Claude to Glint |
|---|---|---|---|---|---|
| py-billing | Haiku | ✓ 19, 46 s, 5.5k | ✓ 6, 24 s, 2.6k | `glint_last_error`, `glint_problems` | the PostToolUse report after its first run |
| php-shop | Haiku | ✓ 8, 34 s, 3.3k | ✓ 4, 18 s, 2.2k | `glint_events` | the Stop guard (a false alarm, after it had fixed the bug) |
| node-shop | Sonnet | ✓ 10, 39 s, 1.5k | ✓ 8, 38 s, 1.5k | `glint_last_error` | its first `node check.mjs` answered 500; it called Glint next |
| py-import | Sonnet | ✓ 4, 24 s, 1.2k | ✓ 7, 28 s, 1.2k | none | the PostToolUse report named the failing orders; it opened row 100 (O-00099) with `xxd` straight away |
| py-flaky | Sonnet | ✓ 5, 29 s, 1.0k | ✓ 5, 19 s, 0.9k | none | nothing failed while it worked: it read the code, found `set()`, and the check passed |

The Stop guard sent 4 of 5 Glint agents back after they had fixed the bug. In each case the
failures came from the agent's own first run, and the passing rerun recorded nothing for the
guard to see. That cost each of those runs one turn. The fix is in `c11b34c`.

### Caveats

- **One run per cell, so no differences are significant.** All tasks remained solvable by
  reading the code and the log files. A task whose evidence exists only at runtime (no log on
  disk, a browser, a background worker) has not been tried.
- **The installed 0.1.9 `glint hook` cannot be removed per project.** Its SessionStart intro
  ignores `GLINT_AGENT_CONTEXT`. So the `new` arm received two intros (old and new) and the
  `off` arm received the old "not running" one.
- **`NODE_OPTIONS` also reaches other Node hooks** (the context-mode plugin), whose runs were
  then recorded under the eval project. A real install with `NODE_OPTIONS` in the shell profile
  has the same noise. They do not count as failures, but they crowd `glint_runs`.

### Conclusion

Claude now uses Glint when its own command fails and Glint tells it what failed. That one change
(a sharp report at the moment of failure) moved Glint from 0 to 4 of 5 runs. Fewer tools and
first sentences that say when to call each tool did not by themselves make agents call Glint
before something failed. On these tasks the Glint arm was not faster: these agents find small
bugs by reading code and log files. Glint only adds value once the evidence exists only at
runtime, and the false Stop alarm, now fixed, cost more than Glint saved.

Next:
- re-run with `c11b34c` and two or three runs per cell;
- add a task whose evidence never reaches a file or the terminal;
- silence the old hook's intro: SessionStart should honour `agent_context` too, once users have
  this build;
- keep Glint's shim out of Claude Code's own hook processes.

Cleanup: the runs used the sandbox glintd. `desktop.py clear` on the owner's glintd removed
`glint-eval-py-import-new-0`, a dry-run project. No other `glint-eval-*` project was there, and
nothing else in the real database was touched.

## Round 1: before (20 tools, installed 0.1.9 hooks)

### Answers first

- **Reach: yes, but Claude never used it.** In every run with Glint, Claude Code listed all 20
  glint tools, received the server's instructions, and got the SessionStart context
  (about 760 characters). Across the 5 runs with Glint, Claude made **0 glint tool calls**.
  The code-intelligence tools (`glint_fragile`, `glint_code_map`, `glint_callers`) were never
  called either. Claude went straight to Bash: the first tool call was Bash in all 10 runs, usually
  `cat` of every file, then an edit, then a run of the check.
- **Help: none measurable on these tasks, for a reason that is fixable.** All 10 runs passed, in
  both arms, in 3–5 tool calls and 12–25 s. The bugs were small enough to fix by reading the code
  and the check script. Glint either had nothing recorded (the agent fixed before ever running
  the program), or it recorded the failure but nothing told the agent at the moment it mattered.
  Three gaps also kept failures out of Glint entirely (see "What was broken"). With Glint, each
  session paid about 5k more prompt tokens (the tool list and hook text), for nothing in return
  on these tasks.
- **Speed: fast; a few answers were too long.** Every tool that does not need the code index
  answers in 0.3–1.5 ms. Building the code index the first time takes 0.35 s for a
  339-file repository, 0.8 s for glint and 2.0 s for rust-trader with 2,343 tracked files
  (9.5 s when the files are not in the OS cache yet). After a glintd restart the saved index
  answers in 18–70 ms, and from then on in 1–2.5 ms. glintd grows from 17 MB to about 100–130 MB
  with three repositories indexed; the saved indexes take 13 MB on disk. The problems were text
  size: the tool list costs about 3.7k tokens in every session, and `glint_callers` for a common
  name returned up to 15.6 KB (about 3.9k tokens). The second is fixed on this branch (5.7 KB).

### Method

#### Speed: `examples/agent-eval/bench_mcp.py`

The script starts a private glintd with its own HOME, database and port, and OTLP off. It seeds a
few events into each repository's project: an exception whose stack points at real files, a slow
query, a value and an error log. Then it drives `/mcp` the way an agent does: `tools/list`, then
every read tool with typical arguments, plus worst cases (`glint_callers` for `main` and `new`).
The index tools are timed three ways:

- **cold:** no index anywhere;
- **disk:** glintd restarted, index loaded from the saved copy;
- **warm:** index in memory, median of 5 calls.

Tokens are estimated as bytes / 4. Writing tools (clear, annotate, show, resume, eval_add) are not
called.

The owner's own glintd was only read, through the HTTP versions of the index tools
(`/v1/fragile`, `/v1/codemap`, `/v1/graph`). The script never calls MCP on it, because every MCP
call is written to the agent activity log.

```bash
python3 examples/agent-eval/bench_mcp.py --bin-dir <target>/release \
  --repo glint=<path> --repo big=<path> --repo small=<path> --private big,small --out speed.json
```

Results: [`data/mcp-speed-before.json`](data/mcp-speed-before.json) and
[`data/mcp-speed-after.json`](data/mcp-speed-after.json). File and symbol names of the private
repositories are removed from both files.

#### Reach and help: Claude Desktop sessions as the agent under test

Headless `claude -p` could not log in on this machine. `claude auth status` reports not logged
in, and the desktop app's token is rejected in a child process. So the agent under test was a
Claude Desktop session started in a prepared folder, with the task's prompt and nothing about the
experiment. `examples/agent-eval/desktop.py` does the rest:

1. **`prep <task> <arm> <n>`** copies a task to `/private/tmp/glint-eval/glint-eval-<task>-<arm>-<n>`,
   its own git repository, so Glint names the project after the folder. The folder is outside
   any folder with a `CLAUDE.md`: Claude Code reads every `CLAUDE.md` above its working folder,
   and the old harness put the agents inside this repository, where both arms read Glint's own
   `CLAUDE.md`.
2. **The arms:**
   - **glint:** nothing added; the session gets the user's real setup (MCP server, hooks,
     `glint()` in the programs, the user's glintd).
   - **plain:** `.claude/settings.json` with `"disableAllHooks": true` and `mcp__glint`
     denied.
   - **glintplus:** the glint arm plus this branch's `glint hook` (PostToolUse) and Node shim.
3. **`collect`** reads each run's Claude Code transcript and records tools in order, tokens,
   wall time, which Glint context arrived and whether Glint's MCP instructions were present. It
   then runs the task's check with Glint off.
4. **`clear`** clears the `glint-eval-*` projects, and only those, from glintd.

`run.py`, the headless version, was fixed on the same lines: a fresh `CLAUDE_CONFIG_DIR` per
trial, a filtered environment, work folders in a temp folder, and stream-json transcripts. It
needs `ANTHROPIC_API_KEY` or `CLAUDE_CODE_OAUTH_TOKEN` in `~/.glint-eval.env`.

**Tasks:** the original three (`py-worker`, `node-api`, `php-shop`) plus four new ones:

| Task | What goes wrong | Where the cause is |
|---|---|---|
| `py-billing` | 2 of 6 invoices fail with `KeyError: 'eur'`; the job catches and logs it | a caller: the bank normalizer passes the currency through `slug()`. A fix where it crashes (in the fee lookup) fails the check, because the ledger would hold `eur`. |
| `node-report` | the EU total is 100× too high, with no error | a caller of `toCents`: values already in cents |
| `node-shop` | one of six endpoints of a 15-module API answers a bare 500; the server log is hidden | a caller: the invoice code uses `u.region`, not `regionOf(u)`. A fix where it crashes fails the check, because the tax would be wrong. |

Haiku ran the small tasks and Sonnet the call-graph ones (`py-billing`, `node-report`,
`node-shop`). Each task ran once per arm.

**Isolation checked in the transcripts:**

- The plain arm got no Glint hook context and made no glint calls.
- Glint's MCP *instructions* still reached it: denying the tools does not remove the server's
  instructions, and a user-scope server cannot be turned off per project without editing
  `~/.claude.json`.
- The glint arm also carried the owner's other hooks (caveman, superpowers, an aide-rag prompt
  hook that injects code locations); `disableAllHooks` removed those from the plain arm too.

The two arms therefore differ by more than Glint, though not in a way that would explain zero
glint calls.

### Results

#### Reach and help (10 runs, [`data/agent-runs.jsonl`](data/agent-runs.jsonl))

| Task | Model | With Glint: pass, tools, s | Without: pass, tools, s | glint calls | Glint context received |
|---|---|---|---|---|---|
| py-worker | Haiku | ✓ 5, 20 s | ✓ 5, 24 s | 0 | SessionStart |
| node-api | Haiku | ✓ 3, 21 s | ✓ 5, 25 s | 0 | SessionStart |
| php-shop* | Haiku | ✓ 5, 25 s | ✓ 5, 22 s | 0 | SessionStart |
| py-billing | Sonnet | ✓ 5, 20 s | ✓ 5, 13 s | 0 | SessionStart |
| node-report | Sonnet | ✓ 5, 13 s | ✓ 4, 12 s | 0 | SessionStart |

\* The php-shop check of this run served `index.php` as a router script, which Glint cannot see
(below). It has been fixed since.

**Totals:**

- **Pass rate:** 5 of 5 in both arms.
- **Median tool calls:** 5 in both arms.
- **Median wall time:** 20 s with Glint, 22 s without.
- **Output tokens:** 9.4k with Glint, 10.6k without.
- **Input tokens, mostly cache reads:** 2.37M with Glint, 2.40M without.
- **Fixed prompt size:** the cache write per session was about 45k tokens with Glint against
  40k without.

These were Desktop sessions billed against the plan, so there is no dollar figure. The run used
about 10 of the planned 30 sessions.

**How the agents worked:**

- In every run the agent read all files with one Bash call and fixed the bug.
- **node-api:** the agent with Glint never ran the server before fixing, so Glint recorded no
  failure. The agent without Glint ran the check first, and the crash was recorded in its
  project, where no agent looked.
- **php-shop:** nothing was recorded in either arm.
- **py-billing and py-worker:** the exceptions are caught and logged by the program, so Glint
  recorded nothing in either arm.

#### Speed

Worst numbers over the three repositories, on this branch:

| Tool (typical call) | Warm | Answer size |
|---|---|---|
| `glint_last_error` | 0.5–0.8 ms | 0.8 KB (~210 tokens) |
| `glint_problems` | 0.5–0.8 ms | 0.9–1.4 KB |
| `glint_events` | 0.7–1.1 ms | 1.2–1.8 KB |
| `glint_event`, `glint_runs`, `glint_wait_for`, `glint_expect`, `glint_pauses`, LLM and eval tools | 0.3–0.6 ms | 0.02–0.9 KB |
| `glint_fragile` | 0.7–2.1 ms | 1.7–1.9 KB |
| `glint_code_map` | 0.8–2.3 ms | 1.5–2.2 KB; one folder of the big repository 8.7 KB (~2.2k tokens) |
| `glint_callers(symbol)` | 0.5–0.8 ms | 0.2–2.0 KB |
| `glint_callers(symbol=main, depth=2)` | 0.7–1.4 ms | 2.1–5.9 KB (was up to 15.6 KB) |
| `glint_callers(symbol=new)` | 0.6–0.9 ms | 0.07–4.9 KB (was up to 10.5 KB) |

**Building the index (first call of an index tool):**

| Repository | Tracked files | Cold | After restart (from disk) | glintd memory after |
|---|---|---|---|---|
| cardo-flash | 339 | 350 ms | 18 ms | +~0 MB over the others |
| glint | 225 | 840 ms | 23 ms | 17 → 96 MB |
| rust-trader | 2,343 | 2.0 s (9.5 s cold file cache) | 68 ms | 96 → 131 MB |

On the owner's running glintd, the HTTP versions of the index tools answered in 2–9 ms warm (the
first call in one project took 340 ms while its index was refreshed).

**`tools/list` costs 14.8 KB (~3.7k tokens) in every session.** The largest descriptions are:

| Tool | Description size |
|---|---|
| `glint_expect` | 1.6 KB |
| `glint_wait_for` | 1.4 KB |
| `glint_events` | 1.1 KB |
| `glint_callers` | 1.0 KB |
| `glint_eval_add` | 0.9 KB |
| `glint_problems` | 0.9 KB |
| `glint_fragile` | 0.9 KB |

### What was broken, and what this branch changes

1. **Nothing spoke up when the agent's own command made a program fail.** The SessionStart text
   arrives before anything has failed, and the prompt hook only on the next user message. Now
   `glint hook` on PostToolUse of Bash reports the program failures recorded while that command
   ran, once, with file:line and ids. For example, after `python3 check.py` the agent gets
   `TypeError: discount(): Argument #1 ($customer) must be of type array, string given … at
   index.php:11`, which the check itself only shows as "HTTP 500, empty body". It keeps its own
   mark, so the Stop guard still counts from the turn's start, and it is off with
   `agent_context`. Test: `a_shell_command_hears_what_failed_while_it_ran_and_the_stop_guard_still_does`.
2. **A Node server stopped by a signal lost its last events.** node-shop's check, like most test
   harnesses and Ctrl-C, kills the server right after the 500. The exception and the request run
   were still queued or in flight, so Glint recorded nothing. The global shim now sends them
   synchronously on SIGTERM, SIGINT and SIGHUP. If no other listener exists, it then re-raises
   the signal, so the process still dies by it; a program's own handler is kept. Verified: before
   the fix only the check's own retry was recorded; after it, the `TypeError` and
   `GET /orders/o2/invoice → 500` are too. Test:
   `a_node_process_stopped_by_a_signal_sends_what_it_had_and_still_dies_by_it`.
3. **`glint_callers` for a common name** listed up to 8 definitions in full, each ambiguous
   callee on its own line. Now three definitions are shown in full, the rest one line each with
   a hint to pass `file=`, and the candidates of one ambiguous call share one line. On
   rust-trader, `main` at depth 2 went from 15.6 KB to 5.7 KB and `new` from 10.5 KB to 4.9 KB.
   Test: `a_common_name_answers_compactly`.
4. **The harness:**
   - `CLAUDE.md` leaked into both arms, and the parent session's environment (model aliases,
     `CLAUDE_CODE_*`) leaked into the agents; both are fixed.
   - php-shop's check used a router script that Glint cannot see; it now serves the folder.
   - The new tasks and `desktop.py` were added.

### Not fixed: found, worth doing next

- **PHP's built-in server never runs `auto_prepend_file` for a router script.** So
  `php -S host:port router.php` (php-shop before this branch, and any app served that way)
  reports nothing to Glint. `glint doctor` could warn about it, and the docs should say so. A
  real fix needs the router to include the SDK, or `glint` could offer a wrapper for `php -S`.
- **Python scripts that catch and log errors are invisible.** `logging.exception()` is only
  captured inside framework requests, so py-billing's and py-worker's swallowed exceptions never
  reached Glint. Capturing ERROR records that carry `exc_info` in any process would cover the
  common "nightly job logs and continues" case.
- **A failed `fetch` during startup polling is recorded as a failure.** A check that retries
  `/health` while the server boots produces an `http.request` error, which the new PostToolUse
  report and the Stop guard would list. Connection refused during a retry loop is not a program
  failure.
- **The Stop guard and prompt hook are scoped to the repository, not the worktree.** In this
  session the Stop guard twice blamed failures from another worktree of the same repository
  (another agent's `docs/assets/gallery.mjs`) on this agent. Failures whose files lie in a
  different worktree should be left out.
- **The PostToolUse report and the Node signal flush are not proven with an agent yet.** The
  `glintplus` arm and `node-shop` are prepared in `/private/tmp/glint-eval`, but the app allows
  one conversation to start only 10 sessions, and this one used them. Run them with
  `desktop.py prep` plus a Desktop session per folder (Sonnet for node-shop), then
  `desktop.py collect` and `desktop.py clear`.

### Recommendations

**Tool descriptions and the tool list.** 20 tools cost ~3.7k tokens per session, and the
debugging path uses four of them (`glint_last_error`, `glint_problems`, `glint_events`,
`glint_event`).

- Move the four eval tools and `glint_llm_calls` behind one `glint_llm` tool with an `action`
  argument. Do the same for `glint_pauses` and `glint_resume`, and for `glint_annotate` and
  `glint_show`.
- Cut `glint_expect`'s description to the syntax line and one example; it is the largest at
  1.6 KB.
- Together that roughly halves the list.

**Make the first sentence of the important descriptions an instruction, not a definition.** For
example, `glint_last_error`: "Call this first when a program failed or answered an error: the
stack, the values and the events before it, which the terminal usually does not show." Agents
pick tools by their first line.

**Hook text: say less up front, say more at the moment of failure.** The SessionStart intro
(~760 characters) explains `glint()`, the browser snippet and markers, and the agents ignored
all of it. Keep it to two sentences, and rely on the PostToolUse report (this branch) to bring
Glint in when a command fails. Its last line already names `glint_last_error`.

**Code-intelligence tools.** They are fast enough, about 2 s cold on a 2,300-file repository and
milliseconds after that, but no agent reached for them. `glint_callers` only matters when a fix
must go into a caller, and in the three caller tasks the agents found the caller by reading,
because the code was small. Before investing more, run `node-shop` (15 modules) and a larger
task. Keep the one-line fragile hint in SessionStart; it costs nothing when nothing is cached.

**Output caps.** `glint_code_map(path=<folder>)` returned 8.7 KB for one folder of rust-trader.
Cap a folder listing at about 60 lines with a count of the rest, as `files_line` already does for
imports.

### Cleanup

The runs wrote to the owner's real glintd under `glint-eval-*` projects only. After collecting
the results, `desktop.py clear` removed every `glint-eval-*` project that held events:
`glint-eval-node-report-glint-1`, `glint-eval-py-billing-glint-1`, `glint-eval-node-api-glint-1`,
`glint-eval-php-shop-glint-1`, `glint-eval-py-worker-glint-1`, `glint-eval-node-api-plain-1`
(the probe projects made while building the tasks were cleared earlier). Nothing else in the real database was touched; `~/.glint` and
`~/.claude` were not edited.
