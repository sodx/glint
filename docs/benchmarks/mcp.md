# Does Glint's MCP reach Claude Code, help it debug, and how fast is it?

Measured 2026-11-28 against glintd 0.1.9 (this branch for the "after" numbers), Claude Code
2.1.317 in Claude Desktop, models `claude-haiku-5-5` and `claude-sonnet-5-5`.

## Round 5: hidden checks, a fixed budget, and the 0.2.5 release

Measured 2026-11-29, branch `bench/round5` (from the 0.2.5 release), 30 runs: 15 pairs of no
Glint (`off5`) against the installed 0.2.5 release (`v025`), Sonnet and Haiku, `claude-sonnet-5-5`
and `claude-haiku-5-5` in Claude Desktop.

### Answers first

- **Does Glint make agents faster? Yes, on these tasks, and now by more than noise.** Over 15
  pairs Glint's agent finished sooner in 12, later in 2, and tied once (median 22 s against 27 s;
  sign test p = 0.013, Wilcoxon p = 0.007). Total time: 322 s against 421 s.
- **Cheaper? Yes.** Glint's agent wrote fewer output tokens in all 15 pairs (median 1.3k against
  1.9k; p < 0.001 on both tests) and read 7.0M cached input tokens against 9.9M. Cache writes
  were the same in both arms (about 48k per session), so Glint adds no fixed prompt cost.
- **Fewer tool calls? Not clearly.** 79 against 98 in all, fewer in 7 pairs, more in 3, equal
  in 5 (p = 0.34). Glint saves reading time more than it saves steps.
- **More reliable? On one kind of task.** Glint's agents passed 15 of 15, the agents without it
  12 of 15. All three misses are the same task, `node-quote`: a request that failed once and
  whose body nobody logged. Without Glint, all three agents (two Sonnet, one Haiku) guessed what
  the app had sent and wrote a fix that passed the visible regression test and failed the hidden
  one. With Glint, all three read the promotion the app had sent and implemented it. Three
  discordant pairs out of three is not significant on its own (exact McNemar p = 0.25), so this is
  a strong case, not a measured rate.
- **Where it did not help:**
  - **`py-settle` and `py-sync`,** the other two tasks built to defeat agents without Glint.
    Every agent solved them by reading the code. A refund that looks up its payment only in the
    current batch, and a retry that resends a request without its idempotency key, are visible
    to a careful reader. The budget (20 tool calls or 8 minutes) never bound: the most any run
    used was 15 calls and 61 s.
  - **Tool calls on small repositories.** On `py-webhook` with Haiku, Glint's agent made 8 calls
    against 5, at the same 18 s.
- **Which 0.2.5 features helped:**
  - **The session start line and the values at the failure did the work**, as in round 4. In
    `node-quote` the decisive text was the failing frame's `promo={kind: "bundle", sku: "TEA-01",
    buy: 3, pay: 2}` (two runs) or the recorded request body (one run), both read with
    `glint_events` on the event `glint_last_error` named.
  - **Compare with last good run, replay and copy as test were never called** in 15 Glint runs.
    The `py-sync` diff line ("timing the whole run: 423 ms, was 90 ms") was available but never
    shown to an agent: the hook prints it only after a command fails, and the agents fixed the
    code before running anything. Replay was never needed, because the values and the body were
    already in the event.
- **Haiku,** where round 4 was mixed: faster in 4 of 5 pairs, tied once (median 26 s against
  36 s), fewer output tokens in 5 of 5, and the one Haiku miss without Glint was `node-quote`.
  Five pairs are too few for a test of their own (p = 0.06 to 0.13).

### What was built

- **Three new tasks.** The evidence is gone from the folder, and the check that grades the run
  is hidden from the agent:
  - **`py-settle`:** a nightly settlement batch aborted. The log line says only
    `batch-1187.json: aborted (KeyError)`, and the batch file is gone. The cause is a refund of a
    payment settled in an earlier batch.
  - **`node-quote`:** one request from the mobile app answered 500. The access log has only the
    status and user agent. The app sent a promotion kind (`bundle`, buy 3 pay 2) that the code
    does not know, and an unknown kind falls through to the fixed amount code with no amount.
  - **`py-sync`:** the sync test failed in 2 of 20 CI runs (seeded runs 7 and 16). A request that
    answers after the client's deadline is retried without its idempotency key, so the line is
    reserved twice.
- **Each new task has two checks:**
  - **A regression check in the folder** that the agent can run. It passes before the fix.
  - **A hidden check** in `/private/tmp/glint-eval-checks`, outside every run folder. A run
    passes only on it.
  - **What the hidden checks catch:** `node-quote`'s quotes bundles and needs the right total,
    so rejecting or ignoring the promotion fails. `py-settle`'s settles refunds of earlier
    payments and compares every payout, so skipping refunds fails. `py-sync`'s forces one 3 s
    answer and one dropped connection, so dropping the retry or raising the deadline fails.
  - **The dry run** (`dryrun_round5.py`): every hidden check fails as seeded and passes with the
    reference fix, in both arms.
- **The two round 4 tasks where Glint mattered** (`py-webhook`, `py-ledger-xl`), with round 4's
  prompts and briefs unchanged.
- **A fixed budget in both arms:** a PreToolUse hook (`budget.py`) refuses any call past 20 work
  tool calls or 8 minutes and tells the agent to report. No run reached it.
- **Collect records more:** every Glint text an agent saw (hook context or a glint tool's
  answer) with the tool call that came next, the glint calls with their arguments, budget
  refusals, and any look outside the run folder.
- **Statistics** (`stats_round5.py`): medians and min to max per cell; over pairs, an exact sign
  test and an exact Wilcoxon signed-rank test; for pass rates, an exact McNemar test.

Rows: [`data/agent-runs-round5.jsonl`](data/agent-runs-round5.jsonl).

### Results

Pass count, then median and range (min to max) of seconds, work tool calls and output tokens.
Sonnet cells have two runs, Haiku cells one.

| Task | Model | Arm | Pass | Seconds | Tool calls | Output tokens |
|---|---|---|---|---|---|---|
| node-quote | Sonnet | off5 | 0/2 | 24 (17 to 31) | 4 (3 to 5) | 2.1k (1.5k to 2.7k) |
| node-quote | Sonnet | v025 | 2/2 | 22.5 (22 to 23) | 5.5 (5 to 6) | 1.4k (1.3k to 1.5k) |
| node-quote | Haiku | off5 | 0/1 | 40 | 8 | 6.4k |
| node-quote | Haiku | v025 | 1/1 | 33 | 7 | 5.0k |
| py-settle | Sonnet | off5 | 2/2 | 18 (17 to 19) | 3.5 (3 to 4) | 1.6k (1.4k to 1.8k) |
| py-settle | Sonnet | v025 | 2/2 | 19 (16 to 22) | 4 (4 to 4) | 1.2k (1.1k to 1.3k) |
| py-settle | Haiku | off5 | 1/1 | 28 | 7 | 4.3k |
| py-settle | Haiku | v025 | 1/1 | 24 | 7 | 3.1k |
| py-sync | Sonnet | off5 | 2/2 | 25 (23 to 27) | 5 (3 to 7) | 1.2k (1.0k to 1.4k) |
| py-sync | Sonnet | v025 | 2/2 | 20.5 (19 to 22) | 2 (2 to 2) | 0.8k (0.8k to 0.8k) |
| py-sync | Haiku | off5 | 1/1 | 61 | 10 | 3.7k |
| py-sync | Haiku | v025 | 1/1 | 26 | 6 | 2.8k |
| py-webhook | Sonnet | off5 | 2/2 | 17.5 (12 to 23) | 4.5 (4 to 5) | 1.0k (0.8k to 1.2k) |
| py-webhook | Sonnet | v025 | 2/2 | 14.5 (10 to 19) | 4 (4 to 4) | 0.8k (0.6k to 1.0k) |
| py-webhook | Haiku | off5 | 1/1 | 18 | 5 | 2.4k |
| py-webhook | Haiku | v025 | 1/1 | 18 | 8 | 2.3k |
| py-ledger-xl | Sonnet | off5 | 2/2 | 34.5 (33 to 36) | 9.5 (8 to 11) | 2.0k (1.9k to 2.1k) |
| py-ledger-xl | Sonnet | v025 | 2/2 | 21 (21 to 21) | 6 (4 to 8) | 1.2k (0.9k to 1.5k) |
| py-ledger-xl | Haiku | off5 | 1/1 | 36 | 15 | 4.5k |
| py-ledger-xl | Haiku | v025 | 1/1 | 26 | 8 | 3.6k |

Significance over pairs (off5 run k against v025 run k of the same task and model; two-sided,
exact):

| Pairs | Seconds (Glint less / more / tie, sign p, Wilcoxon p) | Tool calls | Output tokens | Pass (off5, v025, McNemar p) |
|---|---|---|---|---|
| all 15 | 12 / 2 / 1, 0.013, 0.007 | 7 / 3 / 5, 0.34, 0.17 | 15 / 0 / 0, <0.001, <0.001 | 12, 15, 0.25 |
| new tasks, 9 | 7 / 2 / 0, 0.18, 0.09 | 4 / 2 / 3, 0.69, 0.44 | 9 / 0 / 0, 0.004, 0.004 | 6, 9, 0.25 |
| round 4 tasks, 6 | 5 / 0 / 1, 0.06, 0.06 | 3 / 1 / 2, 0.63, 0.38 | 6 / 0 / 0, 0.03, 0.03 | 6, 6, 1.0 |
| Sonnet, 10 | 8 / 2 / 0, 0.11, 0.07 | 4 / 2 / 4, 0.69, 0.44 | 10 / 0 / 0, 0.002, 0.002 | 8, 10, 0.5 |
| Haiku, 5 | 4 / 0 / 1, 0.13, 0.13 | 3 / 1 / 1, 0.63, 0.38 | 5 / 0 / 0, 0.06, 0.06 | 4, 5, 1.0 |

What Glint's agents did with Glint (15 runs):
- **Session start:** the line arrived in all 15.
- **Calls:** 8 runs called `glint_last_error`, 3 also called `glint_events`. No run called
  `glint_runs` (no diff, curl or replay) or `glint_last_error action=test`.
- **First step:** 7 runs made no glint call first. In 3 of them the first command opened the
  file the session line named (`cat settle/refunds.py`, `cat ledgerkit/fx/convert.py`,
  `cat shop/handlers/payments.py`); the other 4 listed or read the whole repository, as the
  agents without Glint did.
- **The failure report** (PostToolUse) reached 8 runs, and its values line was in 6. In
  `py-ledger-xl` it was followed by reading the bank C mapping, the file with the cause.
- **A false hint:** twice, on `py-webhook`, the hook said "Glint recorded nothing during this
  failure: this project catches its errors". That was after the agent ran `check.py`, which
  prints its result as text. Both agents ignored it.

### Caveats

- **30 runs, not 60.** The plan was three runs per cell (60 sessions). The desktop app lets one
  session start only a limited number of sessions over its lifetime, so this session and the
  runner that took over could start 30 in all. So Sonnet has two runs per cell and Haiku one, and
  the per-model and per-task tests are underpowered. The pooled time and token results hold at
  this size; the reliability result does not, on its own.
- **The tasks are built for Glint.** The new tasks keep the evidence only in Glint, by design,
  and grade with hidden checks. They measure what Glint can do when the evidence is gone, not
  how often that happens in real work. Two of the three still fell to code reading.
- **Five sessions ran at once,** both arms of a pair side by side, so machine load hits both
  alike, but single times carry a few seconds of noise.
- **Isolation:**
  - **Hidden checks:** no agent opened the hidden checks, the harness or another run's folder.
  - **The notes folder:** four no-Glint runs and one Glint run listed the shared side-session
    notes folder the app names in every brief. It was empty for the whole experiment. One no-Glint
    run also listed the folder's parent (names only, nothing read).
  - **Other hooks:** both arms carried the owner's other hooks (caveman, superpowers, aide-rag,
    which writes an index into `.aide/` in each folder).
- **A leak from building the tasks.** Before the harness set `GLINT_ENABLED=0` for manual runs,
  19 events from task scripts reached the real glintd under the shared project `glint`
  (`AuditError` from `py-sync`, 500s from `node-quote`). There is no per-event delete, and
  clearing `glint` would remove other work, so they were left. No agent run or seed reached the
  real glintd.
- **The 0.2.5 Python SDK records only ERROR logs outside a web request.** So a plain script that
  passes records nothing, and compare with last good run has no base for it. `py-sync`'s CI was
  made a unittest suite, whose runs always record a summary, so the diff could work at all.

### Conclusion

Glint 0.2.5 makes agents faster and cheaper on debugging tasks where something already failed:
about a fifth less time and a quarter fewer output tokens, consistent across 15 pairs and both
models. It makes them more reliable on one kind of task, a failure whose input nobody kept: there
the agent without Glint guesses, and three times out of three it guessed wrong. When the cause can
be read from the code, Glint only saves time.

The 0.2.5 features that did the work are the oldest ones: the one-line session start and the
values at the failure. Compare, replay and copy as test went unused.

Next:
- **`glint_last_error` on a failed request should show its exception's frame values and the
  request body,** or name `glint_runs action=curl`. In `node-quote` every agent needed a second
  call (`glint_events`) to see either.
- **Show the diff line where agents look first:** in the session start line or in
  `glint_last_error`'s first lines, not only after a failing command.
- **Record a passing script run** (a summary event) so compare with last good run has a base
  outside tests and requests.
- **Silence the "recorded nothing" hint** when the failing command is a check that prints text.
- **More runs:** the missing 30 sessions (Sonnet run 3, Haiku runs 5 and 6), started from
  separate sessions, with `examples/agent-eval/round5-runbook.md`.

Proposed README sentence: "In our benchmark (30 Claude Code runs, five debugging tasks, Sonnet
and Haiku), agents with Glint finished sooner in 12 of 15 paired runs and wrote fewer output
tokens in all 15; on a failure whose request nobody logged, they fixed it 3 times out of 3,
agents without Glint 0 out of 3."

Cleanup:
- **Sandbox:** the 0.2.5 sandbox glintd (:23765) was cleared of its 30 `glint-eval-*` projects
  and stopped.
- **Real glintd:** it holds no `glint-eval-*` project. `~/.glint` and `~/.claude` were not edited.

## Round 4: values at the failure, silence otherwise

Same day, branch `claude/mcp-round4` (from the 0.1.10 release), 20 runs.

### Answers first

- **Does Glint help now? Yes, modestly, and it never cost a run.** All 20 runs passed. Over the
  8 pairs of round 4 against no Glint (four tasks, Sonnet and Haiku), round 4's agents took:
  - **time:** 186 s against 226 s;
  - **tool calls:** 46 against 54;
  - **output tokens:** 14.8k against 18.0k;
  - **cache reads:** 4.32M input tokens against 5.35M.

  It was faster in 6 of 8 pairs. The two exceptions were Haiku runs that read everything anyway
  (py-race 48 s against 44 s, web-coupon 25 s against 20 s). The clearest case is py-ledger-xl, a
  545-file repository: 22 s and 9 tool calls with Glint against 43 s and 13 without on Sonnet,
  26 s and 9 against 36 s and 13 on Haiku. One run per cell, so treat the size of the gain as a
  hint, not a measurement.
- **Round 4 against the 0.1.10 release (Sonnet):** 70 s and 20 tool calls against 125 s and 24.
  The release was slower than no Glint at all (100 s). Its session start tells the agent to call
  `glint_last_error` "before reading the code", adds the old introduction and a fragile-files
  line, and its failure report has no values. Three of its four agents called `glint_last_error`
  first and then read the code anyway.
- **What changed behaviour:**
  - **The one-line session start.** When a failure was recorded before the session, the agent's
    first command went straight to the named file (`cat shop/handlers/payments.py`,
    `cat public/js/rules.js`, `cat ledgerkit/fx/convert.py`). Without Glint, every agent started
    with `ls -R`.
  - **The values line.** It changed the fix in py-webhook on Sonnet. The failure report showed
    `payment={…, 'metadata': {}, 'client_reference_id': 'o-1042'}`, and the agent edited the
    handler in its next call. The agent without Glint read the provider docs and decoded the
    check's payloads to find the same field.
- **What did not:**
  - **The file line.** It never arrived when it could help, because agents read files with
    `cat` in Bash, not with the Read tool. It only appeared after an edit, when the agent already
    knew.
  - **py-race.** Both Sonnet agents read all six files in one command and fixed the lost update
    without running anything. The Haiku agents ran the check first, in both arms.
- **Is the silence real?** Partly. Round 4's own hook adds nothing when no failure is recorded,
  and its session line asks for `glint_last_error` only when there is a failure for it to return.
  Every `glint_last_error` call in these runs returned the seeded failure, not "No program
  failures". But the installed 0.1.9 hook still adds its old introduction in every arm, including
  off, because it ignores the setting meant to silence it (round 2 found the same). Users who
  install 0.1.11 lose that line.
- **Not run:** the 0.1.10 arm on Haiku, 4 runs. The app starts at most 10 sessions per request.

### What changed

1. **No talk without news.**
   - Session start says nothing unless this checkout had a failure in the last 24 hours. Then
     it adds one line naming the newest failure. It is also silent when glintd is down or agent
     context is off.
   - The MCP instructions and `glint_last_error`'s description ask for it only after something
     failed. The session-start fragile-files line is gone.
2. **Values at the failure.**
   - On an uncaught or logged exception, the SDKs attach `frames[].vars` (PROTOCOL.md): the
     failing frame's locals and the caller's arguments.
     - **Size:** about 300 bytes in all, up to 160 characters per value.
     - **Secrets:** secret-looking names are hidden by the SDK, and again by glintd's
       redaction.
   - How each runtime reads them:
     - **Python:** from the traceback.
     - **PHP:** from the trace's arguments (the global prepend turns
       `zend.exception_ignore_args` off).
     - **Node:** through an inspector session on the program's own thread. It pauses on
       exceptions thrown in app code for about 65 microseconds each, drops to uncaught-only for
       five seconds past 200 a second, and stays off with `GLINT_LOCALS=0`.
     - **Browser:** none. JavaScript shows frame values only to a debugger.
   - The failure report shows one line, `at convert.py:6  amount=98264  currency='gbp'  ←
     make_entry(txn=Txn(…))`. The code-graph line remains only when the bad value came in as a
     parameter, and names only callers on the stack.
   - Paths are relative to the checkout, and a browser frame's dev-server URL becomes the file
     it was served from.
   - The report measured 250 to 510 bytes on these tasks.
3. **A file's failures when the agent opens it.** On Read, Edit or Write of a file that failed
   in the last 7 days, one line ("this file failed 9 times in the last 7 days, last KeyError:
   'gbp' at line 6 (…)  currency='gbp'"), once per file per session, in 13 ms.

### Tasks

The failure always happened before the agent arrived. A seed step records it under the arm's
Glint, then deletes its trigger before the folder's first commit, so neither the files nor
the git history hold it. Every check reports counts only.

| Task | What the agent cannot just do | Cause |
|---|---|---|
| `py-webhook` | replay the payload: it was never stored, and `logs/app.log` says only `webhook evt_1Pq9F failed: KeyError` | payment-link payments carry the order in `client_reference_id`, not `metadata` |
| `web-coupon` | know the coupon: only a click with one coupon throws, in the browser | a coupon without an order minimum has no `min`; `rules.js` reads `coupon.min.cents` |
| `py-race` | trust a rerun: about one run in five fails; the check wants 40 clean runs | `Inventory.take` reads, calls the slow ledger, then writes a stale level |
| `py-ledger-xl` | read the repository: 545 files with look-alike helpers | round 3's bank C mapping, buried deeper |

Arms:
- **`off`:** no Glint.
- **`v0110`:** the 0.1.10 release, sandbox glintd on 23763.
- **`round4`:** this branch, sandbox glintd on 23764.

Rows: [`data/agent-runs-round4.jsonl`](data/agent-runs-round4.jsonl).

### Results

Tool calls, seconds and output tokens per run; all 20 passed.

| Task | Model | off | v0110 | round4 | glint calls (round4) |
|---|---|---|---|---|---|
| py-ledger-xl | Sonnet | 13, 43 s, 2.8k | 9, 23 s, 1.6k | 9, 22 s, 1.6k | `glint_last_error` |
| py-ledger-xl | Haiku | 13, 36 s, 4.7k | not run | 9, 26 s, 3.5k | `glint_last_error` |
| py-webhook | Sonnet | 4, 13 s, 0.9k | 6, 36 s, 1.1k | 3, 11 s, 0.7k | none |
| py-webhook | Haiku | 7, 26 s, 3.1k | not run | 6, 17 s, 2.3k | `glint_last_error` |
| web-coupon | Sonnet | 5, 24 s, 0.9k | 6, 31 s, 1.1k | 6, 25 s, 1.1k | none |
| web-coupon | Haiku | 4, 20 s, 2.0k | not run | 4, 25 s, 1.8k | none |
| py-race | Sonnet | 2, 20 s, 0.8k | 3, 35 s, 1.3k | 2, 12 s, 0.7k | none |
| py-race | Haiku | 6, 44 s, 2.9k | not run | 7, 48 s, 3.1k | none |
| **Sonnet total** | | **24, 100 s, 5.4k** | **24, 125 s, 5.0k** | **20, 70 s, 4.1k** | |
| **Haiku total** | | **30, 126 s, 12.6k** | | **26, 116 s, 10.7k** | |

Cache reads: off 5.35M, round4 4.32M (8 runs each); v0110 2.04M against round4's 1.76M on the
four Sonnet runs. Cache writes were the same in every arm (about 46k per Sonnet session, 50k per
Haiku one), so the fixed prompt cost of round 4's Glint is close to zero. Input tokens outside
the cache were under 30 per run.

### Caveats

- **One run per cell.** The direction is consistent on Sonnet, mixed on Haiku, and a
  difference of a few seconds is within run to run noise.
- **The Mac restarted twice between the first 10 runs and the rest.** That wiped `/private/tmp`,
  so the sandboxes and folders were rebuilt and reseeded; the seeds and binaries are the same.
  After the restart this shell's `python3` was the system 3.9, with which the Python seeds
  recorded nothing, so they were rerun with Homebrew's Python before any agent started.
- **The installed 0.1.9 hook** added its old introduction in every arm. That costs both arms the
  same few hundred tokens, but it means "silent when nothing failed" was not observed end to end.
- **Leaks into the real glintd.** The web tasks' dev server falls back to the real glintd's
  address when `GLINT_URL` is unset, and the browser script ignores `GLINT_ENABLED`. So the off
  arm's seed and the checks that `desktop.py collect` reruns sent browser errors to the real
  glintd. Every such project was a `glint-eval-*` one and was cleared (below). The harness now
  points both at a closed port.

### Conclusion

Glint now earns its place on tasks where the evidence is gone or hard to reproduce. Three things
together did it: a session that stays quiet unless something failed, one line naming the failure
that happened before the agent arrived, and the values the failing frame held. The code graph
helps only as the "came in as a parameter" hint, and the file line did nothing, because agents
open files with `cat`.

Next:
- **The file line:** match `cat`, `sed -n` and `head` of a file in Bash commands (PostToolUse
  of Bash with the file path in the command), or drop it.
- **More runs:** the 0.1.10 arm on Haiku, then two more runs per cell.

Cleanup:
- **Sandboxes:** both were cleared of their `glint-eval-*` projects and stopped.
- **Real glintd:** `desktop.py clear` removed `glint-eval-web-coupon-off-1`,
  `glint-eval-web-coupon-off-2`, `glint-eval-web-coupon-round4-1`, `glint-eval-web-cart-off-1`,
  `glint-eval-web-cart-new-1` and `glint-eval-web-cart-graph-1`. The web-cart ones came back
  when round 3's folders were rechecked.
- **Second pass (the last 10 runs):** both sandboxes were cleared again and stopped. The real
  glintd held no `glint-eval-*` project this time, with the harness fix in place.
- `~/.glint` and `~/.claude` were not edited.

## Round 3: runtime-only evidence, and the code graph at the moment of failure

Same day, branch `claude/mcp-round3-c90c0c`, Sonnet 5.5, 9 runs.

### Answers first

- **Does the tree-sitter code graph help Claude debug? Not measurably, even when it is put in
  front of the agent.** The callers now ride along with the failure report, and they reached
  the agent in all 3 runs that had them.
  - **py-ledger:** the agent opened the named caller two calls later, but it found the fix
    another way. It grepped for the right helper (`normalize_currency`) and read bank C's
    mapping. The caller line was true but one hop short: the bad value is made by code that is
    not on the stack and not a caller.
  - **web-cart and py-jobs:** the agent's next command read every file in the folder anyway,
    so the line could not change what it did.

  No agent called `glint_callers` or `glint_fragile`. The graph arm's median time was 29 s,
  against 23 s for the round-2 build and 33 s without Glint. With one run per cell, that
  difference is noise.
- **Does Glint make Claude faster or more reliable when the evidence exists only at runtime?
  More reliable: no, because every agent succeeded without it. Faster: a little, not proven.**
  All 9 runs passed. With Glint (new and graph together):
  - median 26.5 s, against 33 s without;
  - 3.6–3.7k output tokens in all, against 4.3k.

  The clearest case is web-cart on the round-2 build. Its error exists only in the browser
  console. The agent read the failure report and edited the right line in its next call:
  5 tool calls and 23 s, against 7 calls and 33 s without Glint. Without Glint, the agent got
  there by starting the server itself and printing the API's answer. Even "runtime-only"
  evidence can be rebuilt by an agent that knows how, and Sonnet does: it copies the
  program's loop into its own script, or calls the API directly.
- **What went right:** the failure report was the only thing that changed what agents did, as in
  round 2. The Stop guard raised no false alarm in any of the 6 Glint runs (`c11b34c` holds).
- **What went wrong:**
  - **A wasted first call.** In 4 of 6 Glint runs the first tool call was `glint_last_error`,
    before anything had run. The session-start text says to call it "before reading the code";
    it always answered "No program failures", so it cost one call each time.
  - **The code lines in `glint_last_error` were never seen.** No agent called it after a failure.

### What changed

1. **Code lines in the failure report** (`glint-index::at`, `GET /v1/graph/failure`). When a
   command fails, the PostToolUse report and `glint_last_error` add up to two lines, for
   example:

   ```
   Code: to_base (ledgerkit/fx/convert.py:4) is called from ledgerkit/posting/entry.py:9 make_entry (on the stack), ledgerkit/reports/fx_summary.py:8 totals_by_currency
   `currency` on the failing line is a parameter: ledgerkit/posting/entry.py:9 passes `txn.currency`; ledgerkit/reports/fx_summary.py:8 passes `row["currency"]`
   ```

   - **The first line** names the callers of the function that threw, with the callers on the
     stack marked.
   - **The second line** appears when the failing line uses one of that function's parameters.
     A parameter named in the error message wins ("month must be in 1..12"). Otherwise it is
     one used as a key or dereferenced (`RATES[currency]`, `zone.base`). The line shows what
     each caller passes for it.
   - **Cost:** 180–350 bytes per report. The report returned in 20–26 ms on the eval
     repositories, including the first failure in a fresh checkout. glintd refreshes a
     checkout's index whenever a failure with a stack arrives from it, and the report waits
     at most 300 ms. Browser stack traces (URLs) resolve by unique file name.
2. **The session-start "Most fragile files here" line no longer needs a cached index.** While a
   fresh checkout is indexed, recorded failures rank its files alone, named relative to the
   checkout.

### Tasks

Each task needed evidence that only exists while the program runs. Each check reports counts
only, so the agent is not told which rows fail. A fix in the wrong place fails the check.

| Task | Symptom | Where the evidence is | Cause |
|---|---|---|---|
| `py-jobs` | "statements: 27 of 30 written" | detached worker processes with stdout/stderr discarded; only the customers whose next period lands on December fail | `add_months` off by one (`divmod(month + n, 12)`) in `statements/months.py`, reached through `run.py` and `cycle.py`; the `ValueError` is in `worker/period.py`, in another process |
| `web-cart` | the page hangs on "Loading your cart…" (the check uses headless Chrome) | the browser console only (`TypeError … reading 'toString'` in `money.js`) | the API's field allow-list drops the gift card's `face_cents`, three files and one process away |
| `py-ledger` | "posted 291, rejected 9" | rejections logged to a silenced logger (`NullHandler`, `propagate = False`) in a 100-file repository with look-alike names (`make_py_ledger.py`) | bank C's mapping runs currencies through `normalize_code` (meant for account codes, lowercases), four files from the `KeyError` in `fx/convert.py`. Fixing the helper breaks account codes; fixing the lookup leaves `gbp` in the ledger. |

Arms:
- **`off`:** no Glint, as in round 2.
- **`new`:** the round-2 build, `20e01fd` with `c11b34c`, on a sandbox glintd on port 23761.
- **`graph`:** this branch, on a sandbox glintd on port 23762.

Sonnet ran every cell, one run each. Rows: [`data/agent-runs-round3.jsonl`](data/agent-runs-round3.jsonl).

### Results

| Task | off | new | graph | glint calls (new / graph) | Code lines (graph) |
|---|---|---|---|---|---|
| py-ledger | ✓ 10 tools, 39 s, 2.1k out | ✓ 10, 36 s, 1.9k | ✓ 10, 29 s, 1.9k | `glint_last_error` first, before any failure / none | arrived; it read the named caller (`entry.py`) two calls later, but found the fix by grepping for `normalize_currency` |
| web-cart | ✓ 7, 33 s, 1.5k | ✓ 5, 23 s, 0.8k | ✓ 7, 30 s, 1.2k | `glint_last_error` first / the same | arrived; its next command read every file in the folder |
| py-jobs | ✓ 3, 21 s, 0.8k | ✓ 7, 23 s, 0.9k | ✓ 3, 20 s, 0.7k | `glint_last_error` first, then again after the report / none | arrived; its next command read every file in the folder |
| **median** | 33 s, 7 tools | 23 s, 7 tools | 29 s, 7 tools | | |

How the agents without Glint found what Glint shows:
- **py-ledger:** after reading the posting code, it wrote a script that ran `make_entry` over
  every transaction and printed the exceptions: 10 calls.
- **web-cart:** it started the server and fetched `/api/cart/u7` itself, then compared the
  answer with the catalog.
- **py-jobs:** it read all the code in one `cat` and spotted the `divmod` bug without running
  anything. The task meant to be "impossible by reading code" was not: a short, well-named
  file gives the bug away.

With Glint, the report after the first failing run named the exception and the failing line,
and in py-ledger the log message "rejected C00271 from bank_c". That message, more than the
code graph, pointed both Glint arms at bank C.

### Caveats

- **One run per cell.** Differences of a few seconds or a couple of tool calls are within run to
  run noise; round 2 saw 20–40 s spreads between similar runs.
- **The tasks were still too small.** Sonnet reads a folder of 10–100 files in one or two
  commands, so a caller line rarely tells it something it has not just read. The graph has a
  better chance where the agent cannot read everything: thousands of files, or a cause in a
  dependency.
- **The real glintd received events under `glint-eval-web-cart-{off,new,graph}-1`** during the
  runs. The source was not determined; most likely the installed 0.1.9 Node shim recorded the
  check's server startup polling. All three projects were cleared (below). Separately, while
  building the tasks, this session's own test runs sent a few failures to the real glintd under
  project `glint`. They were left there, because clearing them would clear the whole project.

### Conclusion

Delivering the code graph at the moment of failure is cheap: about 25 ms and 300 bytes. It is
correct and it reaches the agent. On these tasks it did not change the outcome or the path,
because Sonnet reads the whole small codebase as its first move, and the decisive clue was
data, not a call edge. The value of Glint on runtime-only tasks came from the failure report
itself: the exception, the file:line and the logged message the program hid. With it, the
agent skipped rebuilding that evidence. That saved a few calls and seconds on two of three
tasks, not enough to call it proven with one run each.

Next:
- **Drop "before reading the code" from the session-start text:** agents take it literally and
  call `glint_last_error` before anything has run.
- **Data provenance instead of call edges:** for the failing value, name the line that last
  assigned the field (`txn.currency` → the `Txn(…)` in `sources/bank_c/rows.py`). That is the hop that would have
  helped in py-ledger.
- **Test the graph where reading everything is not an option:** 1,000+ files, two runs per cell.

Cleanup: both sandbox glintds were cleared of their `glint-eval-*` projects and stopped. On the
real glintd, `desktop.py clear` removed `glint-eval-web-cart-off-1`,
`glint-eval-web-cart-new-1` and `glint-eval-web-cart-graph-1`; a search of its agent sessions
and runs found no other `glint-eval-*` project. `~/.glint` and `~/.claude` were not edited.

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
