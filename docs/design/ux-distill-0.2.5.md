# UX distill pass, 0.2.5

Cognitive-load pass on `ui/index.html`: fewer visible words, smaller type steps, explanations behind
a `?`, and a file glyph wherever code is shown. Measured at 480 px wide, light and dark, on the same
seeded data (9 problems, one failing `node --test` run, one handled error, the e2e examples).

## Measured numbers

Visible words (text nodes, hidden and screen-reader-only text excluded):

| Screen | Before | After |
| --- | --- | --- |
| Problems | 287 | 253 |
| Code (Fragile files, folded) | 1024 | 858 |
| Agents | 90 | 79 |
| Settings | 392 | 315 |
| Run with an open event | 64 (a different, uncaught run on the old DB) | 50 (node:test run) |

Explanations printed on screen by default: 4 paragraphs before (`view-foot` under Problems, Code,
Agents, and the Problems group footers when a group was open); 0 after, each behind a `?`.

Type sizes in use, px (before to after): body rows 15 to 14, secondary and menus 14 to 13 (the same
size as secondary, told apart by weight), answer line 18 to 16, page title 24 to 22. Meta (12) and
caps (11) unchanged. Row height token 40 to 36.

Other changes: the Code view shows 8 files and folds the rest; stack frames show 5 and fold the
rest; file names in frames, snippet headers, problem rows and the Code view carry a neutral file
glyph (`i-file`, 12 px, stroke set) instead of the solid brand marks, which did not survive 12 px.
Language and framework marks stay only where a run is named (the run head). Long mono values wrap
instead of overflowing; the age in the run head no longer wraps to a second line. Settings hints
are shorter; the one-time explanations are gone from the page.

## Looked at

Problems, Runs with an open event, Code (fragile list, folded and open), Agents, Settings, at
480 px light and dark and at 1280 px dark. `check_tokens.py` passes; `cargo test --release -p
glint-server` is green. The gallery was regenerated with `docs/assets/gallery.mjs`.

## Left, and why

- First-run and the Docs pages were not re-measured; their text is generated or only seen once.
- The Code map and call graph keep their layout; only their file marks changed.
- The fragile "why" reasons are server text (Rust). Shortening them needs a protocol change, so they stay.
- Brand marks for files were dropped rather than tuned: at 12 px they read as a muddy logo.

## Second pass: repetition, not length

Most of the load came from saying the same thing twice, not from long text.

- The status line keeps one line when the run open below already shows the failure, and drops "N more problems" on the Problems tab, where the list itself is the rest.
- Problem rows are one target each: the whole row opens the latest occurrence. The nine repeated "Open latest" buttons are gone, so titles get the full width (all nine problems fit at 480 px instead of eight).
- Meta lines say only what changes a decision: the file, the count when it is more than one (`3× in 2 runs`), and how recent. "once", "seen" and "first …" are gone.
- The run action row shows two actions; Copy as test, Replay and Copy as curl sit behind More when there are more than three.

## Third pass: working memory, one key for the main task, response time

Measured on the same window (glint project for the look, a seeded `bench` project for load).

Visible elements per collapsed event row, at rest (counted from the DOM):

| Row | Before | After |
| --- | --- | --- |
| Log or failure (has file:line) | icon, text, read-by pill, time (file:line hidden) | icon, text, file:line (read-by pill only for failures; time on hover) |
| Measure in a call tree | icon, text, duration bar, duration, time | icon, text, duration bar (kept: it compares siblings) and duration |
| Measure, root or leaf | icon, text, duration bar, duration, time | icon, text, duration |
| Other (value, SQL, note) | icon, text, time | icon, text |

Time shows on hover and when the row is open. The file:line of a measure, the time of every other row and
the duration bar outside a call tree come up on hover or open. Focus adds nothing but the inset ring.

Keys for the main task (see the top failure, give it to a coding agent):

| Start | Before | After |
| --- | --- | --- |
| Problems | click the problem row, click Copy for agent in the run head: 2 clicks (about 4 s by KLM) | `A`: 1 key from any screen (about 1.5 s) |
| Runs, failure open | click Copy for agent: 1 click (about 2.7 s) | `A` |

`A` copies the failure on top (the status line's, else the latest) with its class, message, frames, run and event id,
and a toast says so. It is in the keys strip, the ⌘K palette ("Needs you") and Docs.

Response time, 20,100 events over 301 runs in the seeded project, plus a 5,001-event run (the window draws 500 rows
at a time). The browser pane throttles animation frames, so the numbers come from a MutationObserver: the time
from the hash change to the last DOM change.

| Interaction | Before (ms) | After (ms) |
| --- | --- | --- |
| Open a run (67 events) | 9 to 20 | about 0 to 20 |
| Switch to Problems | 9 to 20 | about 0 to 15 |
| Open the run menu | 35 | 6 |
| Expand the root of the 5,001-event run | 80 | 59 |
| Search "row 4" in that run | 68 | not reproduced (inconclusive) |

Nothing measured is over 100 ms, so no virtualisation was added. The closest are the root expansion and search on the
5,001-event run; the 500-row cap already bounds them.

Row anatomy: focus on code-map files now uses the same inset ring as event, problem, and menu rows (it had an outline).
Other rows keep their own spacing and meta lines; one anatomy for all of them is not done yet (see below).

## Left, and why

- Row anatomy is only partly unified: problem rows keep a meta line with an icon (file, age), menu items and
  agent sessions keep their own padding. A single shared row class needs its own pass with each list's pane.
- Tesler: the choices the window still asks for are the Settings editor select, the three Agents selects
  (window, project, read-within), and the test runner select on a failed run (it defaults to "Project's runner").
  None were changed: each needs a decision on the project's own detection first.
- The `A` shortcut copies the top failure, not the one the user has open. Opening a failure and copying it from its
  pane still copies that one.
