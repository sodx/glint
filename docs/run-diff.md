# Compare with the last good run, and findings

Two views built only from what Glint already records. Neither adds capture or changes the
protocol.

## Compare with the last good run

A failed run is compared with the most recent run of the same thing that passed, in the same
project. The answer is a short list of what the failed run did differently.

### What counts as the same thing

| Run kind | Same when |
| --- | --- |
| request | Same method and route. Path segments that look like ids are blanked, so `GET /orders/771` and `GET /orders/9` are both `GET /orders/:id`. The query string is left out. |
| test | Same runner (the first word of the summary, such as `pytest` or `jest`). Among those, a run with the same number of tests comes first, so a run of one file is compared with an earlier run of that file rather than the whole suite. |
| job, script | Same calling file of the first event, and the same name (root measure or first label) with numbers and quoted values blanked. |
| browser | Same page URL without the query, id-like path segments blanked. |
| agent session | Never compared. |

Id-like segments are digits (`771`), hex of 8 characters or more and UUIDs, and short prefixed
numbers such as `o2`, `u-12` or `ord_99`.

A passing run has no failures of its own. Failures a passing test run expected (a mock answering
500) do not count against it. The base is the newest passing run that started before the failed
one. When none did, Glint uses the first passing run after it, which shows what the run looks like
once fixed, and says so.

### What is compared

Step by step, in run order:

- values sent with `glint()`, matched by label and calling line;
- SQL statements, matched by shape (literals and placeholders blanked, `IN` lists folded), with
  their bindings, row counts and errors;
- outgoing HTTP calls, matched by method and URL shape, with their status;
- log lines, matched by template, that appear in only one of the two runs;
- timings that changed a lot: three times longer or shorter and at least 100 ms apart, for a
  statement, a call, a nested measure, or the whole run (slower only, since a failed run often
  stops early);
- the values the failing frame held.

Differences are sorted by how much they tend to explain: a statement that failed, a lookup that
found rows before and none now, an HTTP call that answers an error now, a value that changed,
different bindings, then log lines, steps present in only one run, and timings. A failed run
usually stops early, so the steps the passing run took after that point are counted, not listed.

### Where to find it

- The window: **Compare with last good run** in the run head of a failed run, and **Compare** on a
  problem, which opens its newest run with the comparison. Each row opens its event.
- The API: `GET /v1/runs/diff?run=<id>[&base=<id>][&project=<name>]` answers `{"diff": …}`
  with `run`, `base`, `same`, `base_is` (`before`, `after` or `asked`), `items` (`area`, `what`,
  `run`, `base`, `id`), `later`, `failure` and `headline`. Without a base, `why` says why.
- Agents: `glint_runs diff=<run>` (and `base=<run>` to pick the other side). `glint_last_error`
  adds one line, only when there is a passing run to compare with. See [agents](agents.md).
- The hook: after a shell command during which a program failed, Claude Code's report adds one
  short line naming the most telling difference, again only when a passing run exists.

## Findings

Findings are things worth a look although nothing failed. They come from the last 7 days of a
project and are computed when asked, from the SQL, root measures, failures and agent edits Glint
already keeps. Glint is about what went wrong, not a profiler dashboard, so findings stay in a
quiet group at the end of Problems, folded, and never reach the status line or the problem count.
Every threshold is cautious: a missed finding costs less than a false one.

| Finding | Reported when |
| --- | --- |
| N+1 queries | One `SELECT` shape ran 10 times or more in one run, with at least half as many different values. The same query with the same value is not counted. |
| Slow SQL | The newest run of a statement took at least 5 times its median over 10 or more earlier runs, and at least 250 ms. |
| Slower than usual | The newest run of a request, job, script or test run took at least 3 times the median of its 5 or more earlier runs (up to 20), and at least 500 ms longer. Duration is the run's root measure, else its first to last event. |
| Flaky | The same test (runner, test count and test name) or the same request, job or script, in the same checkout, went from passing to failing and back at least twice, with at least two failures, and no code change in between. |

"No code change" means: no coding agent edited a file of the project in that time (Claude Code's
`Edit`, `Write`, `MultiEdit` and `NotebookEdit` calls, as the hooks record them), and none of the
files the failures name (where they were reported, their own stack frames, the test file) changed
on disk since the first run of that span. When none of those files can be read on this machine,
the test is not called flaky. Runs in different worktrees are different checkouts and never count
together.

### Where to find it

- The window: Problems, under the failures, as **N findings: nothing failed, worth a look**.
- The API: `GET /v1/findings?project=<name>` answers `{"findings": […]}` with `kind`
  (`n_plus_one`, `slow_sql`, `slower`, `flaky`), `title`, `detail`, `run`, `id`, `last` and `runs`.
- Agents: `glint_problems kind=findings`.

The code lives in `crates/glint-core/src/diff.rs` and `crates/glint-core/src/findings.rs`, with
the thresholds as constants at the top of each file and tests next to them.
