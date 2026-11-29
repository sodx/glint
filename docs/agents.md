# Coding agents

`glint install` registers Glint's MCP server with the agents it finds, by their settings folder,
their app or their command (Claude Code also by its VS Code, Cursor or Windsurf extension). Claude Code gets it at user scope, so every project sees it. Cursor, VS Code, Windsurf and Gemini CLI
get the server over HTTP, and Codex over stdio. Claude Code, Codex, Gemini CLI, Cursor and GitHub
Copilot also get Glint's hooks, which tell the agent what failed at the moment it happens and put
its session next to your program's events (`~/.claude/settings.json`, `~/.codex/hooks.json`, the
`hooks` of `~/.gemini/settings.json`, `~/.cursor/hooks.json`, `~/.copilot/hooks/hooks.json`).
Existing settings are kept, your own hooks included. Before each change Glint
keeps a copy named `<file>.glint-backup-<time>` (the newest five per file), and it replaces a file
in one step, so an agent never reads half of one. A file that exists but cannot be read, or is not
plain JSON, is left alone with a hint. For Claude Code, Glint adds the new server entry before it
removes an old one, and puts the old one back if the new one fails. `glint uninstall` removes
exactly what was added. An agent loads Glint when a session starts, so start a new one after setup.

## What Glint sees

When an agent connects, the MCP server gives it the same short contract as this section, so it
uses Glint for what Glint does. The text lives in `crates/glint-mcp/src/lib.rs` (`INSTRUCTIONS`),
stays under 1.5 KB (a test checks), and the hook's lines never say otherwise.

Recorded with no code, in development, once `glint install` has run: uncaught errors in PHP,
Python and Node with the stack and the failing frame's values; requests that answered 5xx and
outgoing HTTP calls that failed; SQL; failing tests of pytest, unittest, jest, vitest, mocha,
`node --test` and PHPUnit; errors a program catches and logs (Python's `logging`, Laravel's `Log`
and Monolog, Node's `console.error`, pino, winston, electron-log); Electron apps in development;
browser errors of a dev page that loads
`<script src="http://127.0.0.1:23600/v1/browser.js" data-project="<project>"></script>`; and what
programs in Go, Java, .NET, Ruby or Rust report over OpenTelemetry (requests, SQL, exceptions,
error logs), and LLM calls reported the same way.

Not seen: errors the app writes only to its own log file (`glint tail <log>` follows one); test
runners other than those above (`glint run` reads their JUnit XML or `FAIL` lines); production builds; and processes started without Glint's shim, such as code
on another machine, a container without `glint docker`, or a shell where NODE_OPTIONS was cleared.

What to do: when a program failed and Glint has it, `glint_last_error` gives the stack, the values
and what ran before it, `glint_problems` what keeps failing, and `glint_callers` the callers when
the cause may sit in one. When Glint cannot see a failure (the app catches it, a test prints it as
text), the agent may add temporary `glint()` calls where it matters: the catch block, the app's
error logger, the failing assertion or its inputs. It runs the program, reads them back with
`glint_wait_for` or `glint_problems`, and removes every one of them once the test or the fix is
done, saying so to the user. To see a value, it does the same with one `glint(value)`.

A failed request can be repeated and turned into a test. `glint_runs run=<run> action=curl` gives
it as a curl command; `action=replay` sends it again to this machine only and returns the answer
and the new run (the agent asks the user first, passes `confirm=true` for anything but GET, and
`fill={"PASSWORD": "…"}` for values Glint redacted). `glint_last_error action=test` returns a
regression test for the newest failure (`id=` or `run=` for another) as text, written for the
project's runner: the one chosen for the project in the window, else the runner Glint saw run its
tests, else its files; `runner=pytest`, `jest`, `vitest`, `node`, `mocha`, `phpunit` or `laravel`
picks another. The agent adds it to the project only if the user wants it.

What not to do: call Glint's tools before anything ran; add Glint to production code; keep a
`glint()` call, or wire Glint in for good (a hook in the app's logger, `glint pipe` in a script),
without the user's OK.

## Which project the tools read

Every tool that takes a `project` reads the project the agent works in, and every answer starts
with a line naming it and how Glint knows:

- `glint mcp`, the stdio server Codex uses, sends the project of the folder it runs in.
- Claude Code, VS Code and Cursor connect over HTTP and say nothing about their folder up front.
  On the first tool call of a session Glint asks them for their workspace folder (the MCP `roots`
  request) and uses that folder's git repository as the project.
- For a client that answers neither, register the server as `http://127.0.0.1:23600/mcp?project=shop`,
  or pass `project` to the tool.

Passing `project` always wins, and `project="*"` reads every project. When Glint cannot tell the
project and several have events, a tool does not mix them: it says so and lists the recent projects.

`glint_wait_for` first looks at the last 10 seconds (`lookback_s`, or everything after an event id
with `after`), so a program the agent ran just before asking counts. Its answer says which window
it searched.

## What the hooks tell the agent

The hooks let Glint talk to the agent, and only when there is something to say. This section
describes Claude Code; Codex, Gemini CLI and Cursor get the same, with the differences listed in
[Codex, Gemini CLI, Cursor and GitHub Copilot](#codex-gemini-cli-cursor-and-github-copilot). At the
start of a session it says nothing, unless programs of this checkout failed in the last 24 hours:
then one line names the newest failure (`glint_last_error` has its stack and values). Two more
lines can join it: today's findings, at most two (an N+1 query, a slow query, a run much slower than
usual, a flaky test), and, when the agent runs Glint's hooks but has no Glint MCP server in its
config, a line saying the Glint tools are missing in this session with the command that adds them.
Nothing is said when glintd is not running. With each of your prompts it gets the failures that happened
since the previous one, so when you write "it's broken" it already has the error and the line. A
list shows the newest five problems, identical failures as one line that says how many times, and
says how many more there are (`glint_problems` groups them all).

After a shell command during which a program failed, it gets that failure: the error, the file and
line, the values the failing frame held (`at convert.py:6  currency='gbp'`), and, when the bad value
came in as a parameter, which caller passed it. When it opens or edits a file that failed in the
last 7 days, it gets one line saying so ("this file failed 3 times, last KeyError: 'gbp' at line
12, 2 h ago"), once per file per session; files that never failed get nothing. When it edits a
file that 8 or more files use and no test mentions, or where slow queries start, it also hears
"careful with this file: 14 files use it and no test mentions it. glint_callers names them.", from
the cached fragile index, so the hook never waits for it. Failing tests read
as the test's name with what it expected and what it got.

When a command fails in its output (a test runner's FAIL lines or failure counts, an
AssertionError, or a non-zero exit with an error line) and Glint recorded no failure for the
project meanwhile, Glint is blind there: the app catches its errors and logs them to a file, or its
tests print results as text. Claude Code then gets one line, once per session and project, saying
so and suggesting temporary `glint()` calls in the catch or at the failing check, read with
`glint_wait_for` and removed after. A permanent hook (a logger, `glint tail`, `glint run`) is
something to offer you, not to add on its own.

When the same shell command that failed earlier in the session runs again and nothing fails, the
agent hears it once: "nothing failed this time; the failure from the earlier run of this command
did not happen again: KeyError: 'price' at crash.py:3". It does not have to rerun anything or ask
Glint to know the fix held.

When the program that failed has a passing run of the same request, test or script in the
project, the report adds one more short line with the most telling difference from it:
"differs from the last passing run: sql SELECT * FROM coupons WHERE code = ?: 0 rows, was 1 row".
Nothing is added when there is no passing run to compare with.

A test command that exits 0 with failures inside (a mock answering 500, a stub that throws on
purpose) is a different case: those failures are expected in tests and the agent hears about them
only when a signature is new, that is when no earlier passing test run of the project had it. Then
it gets one short line, at most once per signature per session: "Tests passed, but 1 new failure
inside: TypeError: bad port at check-ai.js:1019. glint_events id=… has it." Nothing is said when
nothing is new. `glint_problems` lists them after the real problems, under "Expected in passing
test runs".

When it wants to finish a turn during which your programs failed, the Stop guard sends it back once
to fix them or say why they are expected (failures expected in a passing test run are not counted). A failure in a file it edited afterwards is left out only
when a later run of the same program passed; otherwise it is listed as possibly fixed. If the
session's start was never marked (Glint was down then), the guard starts counting from that point
on instead of staying off. Both behaviours can be turned off in Settings. The hook command quotes
its path, so a home folder with spaces works.

### Codex, Gemini CLI, Cursor and GitHub Copilot

The same command runs for every agent, `glint hook --agent <claude|codex|gemini|cursor|copilot>`. It
turns the agent's hook payload into Claude Code's, so the reports, their limits and the once per
session rules are the same, and writes Glint's answer in the agent's own format. What differs:

- Codex: everything above. Codex runs a new hook only after you trust it, so open `/hooks` in
  Codex once after `glint install` (it warns at startup until then). Codex gives a shell
  command's output but not its exit code, so the blind spot line comes only for failing tests.
  Codex reads files with shell commands, so the file line comes when it edits a file, not when
  it reads one.
- Gemini CLI: everything above. The failure report is appended to the shell command's result
  (AfterTool), the prompt news to your prompt (BeforeAgent), and the Stop guard rejects the
  answer once (AfterAgent) with the reason as the next prompt.
- Cursor: the session line, the report after a shell command, the file line and the Stop guard
  (a follow up message, sent once). Cursor cannot add anything to your prompt, so the failures
  since the previous prompt are not listed there; the next shell command or the Stop guard still
  names them. Cursor also runs Claude Code's hooks from `~/.claude/settings.json`; when Glint's
  Cursor hook is installed, the Claude Code one leaves Cursor's events to it, so you hear each
  failure once.
- GitHub Copilot (VS Code agent mode and the Copilot CLI): everything above, with Copilot's own
  tool names read as Glint's. Glint registers the hooks under the PascalCase names Copilot reads
  in its VS Code format (`SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`).
  The failure report and the file line reach the agent as `additionalContext`, and the Stop guard
  is a `decision: block`. Copilot reads the file from `~/.copilot/hooks/`, the same folder for both
  hosts; repository hooks need a trusted folder, and Glint installs only the user one.

Each agent's session shows up in Glint under its own name ("Codex session", "Cursor session"),
and the Agents view counts what each one was told. `glint doctor` says per agent whether the
hooks are there. The details, with the agents' docs, are in
[the design note](design/agent-hooks.md).

## Comparing runs and findings

`glint_runs diff=<run>` compares a failed run with the last passing run of the same request, test
or script (what "the same" means per kind is in [run-diff.md](run-diff.md)). The answer is one
line naming both runs, then one line per difference, most telling first, at most 12:

```
run req-8f21c (1 errors, 14:02:11) vs the last passing run req-7a90d (13:55:40), same request POST /checkout
sql SELECT * FROM coupons WHERE code = ?: 0 rows with ["SUMMER"], was 1 row with ["summer"]
http POST pay.example/v1/charges/:id: 402, was 200
value coupon @ cart.py:12: SUMMER, was summer
4 later steps of the passing run did not happen here (this run stopped)
failed with KeyError: 'total': values at cart.py:40  coupon=None
```

`base=<run>` compares with that run instead. `glint_last_error` adds a single line, "differs from
the last passing run (<run>): …; glint_runs diff=<run> has all", only when such a run exists.

`glint_problems kind=findings` lists what is worth a look although nothing failed: N+1 queries,
slow SQL, runs much slower than usual and flaky tests or requests, one line each with the run and
an event id. The thresholds are cautious and listed in [run-diff.md](run-diff.md). The tool count
stays at 10: both are options of existing tools.

## Running an app for a while

Some programs never end on their own: an Electron app, a dev server. `glint run --timeout 20 --
npm start` runs one, stops it and everything it started at the time limit, and prints the failures
Glint recorded from those processes. An Electron app keeps its windows hidden and unfocused and
uses a temporary `userData` folder meanwhile, so the agent does not get in your way. The MCP
instructions mention it, so agents find it without a launcher of their own. Details in
[Errors and frameworks](capture.md#running-a-program-with-glint-run).

## The Agents view

<img alt="The Agents view: tool calls by Claude Code and Cursor, which tools they used, and how soon a failure reached them" src="assets/agents.png">

The Agents view (`g`) shows what agents did with Glint: which ones connected, which tools they
called, how many failures they read and how soon after the failure happened. Agent sessions are
listed there too, grouped by project, each with the events it was shown and a way to open it. They
are not program runs: they are not in a project's runs, and their failed tool calls are never
counted as failures (no red status line or tray, no problem). Inside a run, events
an agent read carry a "read by" mark. The view decides what it shows: the shortest of 24 hours,
7 days and 30 days that holds at least three agent sessions, in the project you are in unless no
agent worked there, and "read in time" as within 10 minutes. The line at the top says so; Change
opens the menus, and a changed value stays until Automatic. `glint stats` prints the same numbers. All of it is recorded
on this machine and kept as long as events. `examples/agent-eval/` is an opt-in experiment that
runs seeded bugs with and without Glint, to measure whether it helps; it costs model usage, so it
never runs in tests.

To connect an agent by hand:

```bash
claude mcp add --transport http glint http://127.0.0.1:23600/mcp   # or: claude mcp add glint -- glint mcp
glint hook --print-config                                          # Claude Code hooks for .claude/settings.json
glint hook --agent codex --print-config                            # or gemini, cursor, copilot: that agent's hook settings
```

[Back to the README](../README.md)
