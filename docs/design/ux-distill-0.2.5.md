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
