---
name: Glint
description: A local debugging desk for developers and their coding agents; one calm, dense timeline that answers first.
colors:
  bg: "oklch(98.7% .003 265)"
  bg-dark: "oklch(16.5% .009 265)"
  surface: "oklch(100% 0 0)"
  surface-dark: "oklch(20% .01 265)"
  hover: "oklch(96.2% .005 265)"
  hover-dark: "oklch(22.5% .011 265)"
  code: "oklch(97.4% .004 265)"
  code-dark: "oklch(18.5% .01 265)"
  line: "oklch(92% .006 265)"
  line-dark: "oklch(26.5% .011 265)"
  line-strong: "oklch(86.5% .008 265)"
  line-strong-dark: "oklch(32.5% .013 265)"
  text: "oklch(21% .012 265)"
  text-dark: "oklch(95.5% .005 265)"
  muted: "oklch(47% .014 265)"
  muted-dark: "oklch(73% .013 265)"
  faint: "oklch(54% .012 265)"
  faint-dark: "oklch(62% .013 265)"
  red: "oklch(54% .2 25)"
  red-dark: "oklch(69% .19 25)"
  red-soft: "oklch(96% .028 25)"
  red-soft-dark: "oklch(25% .055 25)"
  amber: "oklch(56% .13 65)"
  amber-dark: "oklch(81% .14 75)"
  amber-soft: "oklch(96.5% .035 75)"
  amber-soft-dark: "oklch(26% .045 75)"
  green: "oklch(52% .13 155)"
  green-dark: "oklch(77% .14 155)"
  green-soft: "oklch(96.5% .035 155)"
  green-soft-dark: "oklch(25% .04 155)"
  spark: "oklch(91% .2 122)"
  spark-dark: "oklch(90% .2 122)"
  accent: "oklch(52% .15 128)"
  accent-dark: "oklch(88% .19 122)"
  accent-soft: "oklch(95% .07 122)"
  accent-soft-dark: "oklch(27% .06 122)"
  num: "oklch(50% .15 245)"
  num-dark: "oklch(79% .11 235)"
  str: "oklch(50% .11 60)"
  str-dark: "oklch(84% .09 80)"
  kw: "oklch(50% .17 300)"
  kw-dark: "oklch(77% .13 300)"
typography:
  display:
    fontFamily: "Mona Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "24px"
    fontWeight: 600
    lineHeight: 1.25
    letterSpacing: "-0.02em"
  headline:
    fontFamily: "Mona Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "18px"
    fontWeight: 600
    lineHeight: 1.25
    letterSpacing: "-0.02em"
  body:
    fontFamily: "Mona Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "15px"
    fontWeight: 400
    lineHeight: 1.5
  body-dense:
    fontFamily: "Mona Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.5
  label:
    fontFamily: "Mona Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 500
    lineHeight: 1
  meta:
    fontFamily: "Mona Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 400
  caps:
    fontFamily: "Mona Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "11px"
    fontWeight: 600
    letterSpacing: "0.07em"
  data:
    fontFamily: "JetBrains Mono, ui-monospace, Menlo, monospace"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.65
rounded:
  sm: "4px"
  md: "8px"
  lg: "12px"
  full: "999px"
spacing:
  sp-0: "2px"
  sp-1: "4px"
  sp-2: "8px"
  sp-3: "12px"
  sp-4: "16px"
  sp-5: "20px"
  sp-6: "24px"
  sp-8: "32px"
  sp-10: "40px"
  sp-12: "48px"
  sp-16: "64px"
  sp-24: "96px"
components:
  button-secondary:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    rounded: "{rounded.md}"
    height: "32px"
    padding: "0 12px"
  button-primary:
    backgroundColor: "{colors.text}"
    textColor: "{colors.bg}"
    rounded: "{rounded.md}"
    height: "32px"
    padding: "0 12px"
  button-danger:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.red}"
    rounded: "{rounded.md}"
    height: "32px"
  button-link:
    textColor: "{colors.muted}"
    rounded: "{rounded.md}"
    height: "28px"
    padding: "0 8px"
  header-control:
    textColor: "{colors.muted}"
    rounded: "{rounded.md}"
    height: "32px"
  field:
    backgroundColor: "{colors.bg}"
    textColor: "{colors.text}"
    rounded: "{rounded.md}"
    height: "32px"
    padding: "0 12px"
  pill:
    textColor: "{colors.muted}"
    rounded: "{rounded.full}"
    height: "20px"
    padding: "0 8px"
  tag:
    textColor: "{colors.muted}"
    rounded: "{rounded.sm}"
    height: "20px"
    padding: "0 8px"
  row:
    rounded: "{rounded.md}"
    height: "36px"
    padding: "8px 12px"
  row-open:
    backgroundColor: "{colors.hover}"
  row-menu:
    rounded: "{rounded.md}"
    height: "36px"
    padding: "4px 12px"
  row-dense:
    rounded: "{rounded.md}"
    height: "28px"
    padding: "0 8px"
  card:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.lg}"
    padding: "16px 20px 8px"
  menu:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.lg}"
    padding: "4px"
  toast:
    backgroundColor: "{colors.text}"
    textColor: "{colors.bg}"
    rounded: "{rounded.lg}"
    padding: "8px 16px"
---

# Design system: Glint

## Overview

**The quiet instrument.** Glint is a precise, calm instrument panel that sits beside the editor
for hours. It answers one question first (is everything fine, and if not, what failed, where, and
how long ago), then gets out of the way. The look is graphite neutrals at very low chroma, one
electric lime spark that means "live" and "focus" and nothing else, and three state colours kept
for what they mean: red for a failure, amber for a program waiting or a warning, green for fine.

This system is a refinement of the look Glint already had, now made explicit: every size, space,
radius, shadow, colour and duration is a token defined once at the top of the stylesheet in
`ui/index.html`, and `ui/check_tokens.py` fails the build when a raw value slips in.

Principles:

- **Answer first.** The status line is the only large type in the window. Everything else is set
  at reading size or smaller.
- **Quiet until touched.** Controls are ghost or hairline at rest and show their state on hover,
  focus and press. The window must not ask for attention it has not earned.
- **Dense, not cramped.** A 4 px grid, a 36 px row and one text column that every pane lines up to.
- **Meaning never by colour alone.** A failure is red and also says "failed"; a level is a word
  in the row and a ring on its node.

## Colors

Colour is OKLCH so equal roles share perceived lightness. Each colour has a light and a dark value
(`:root[data-theme="light"]` and `:root[data-theme="dark"]`); the frontmatter lists the dark value
under the `-dark` key. A script in the page head sets `data-theme` before the first paint from the
system setting, or from `?theme=light|dark`, or from the gallery's theme switch.

- **Graphite neutrals (hue 265).** `--bg` the window, `--surface` raised things (cards, menus,
  inputs in the header), `--hover` the tint of hover and of the open row, `--code` code blocks,
  `--line` and `--line-strong` hairlines and control edges.
- **Text.** `--text` for content, `--muted` (above 6:1 on every background) for secondary text,
  `--faint` (still 4.5:1 or more on `--bg`, `--surface` and `--hover`) for meta: times, file:line,
  hints. Nothing lighter carries text.
- **The spark (hue 122).** `--spark` is the brand glint: the live mark in dark theme and search
  highlights. `--accent` is its readable form: focus rings, the caret, the selected tab, the open
  file link on hover, the switch when on. `--accent-soft` is its wash: text selection, a new row
  arriving, agent notes, the focus halo.
- **States.** `--red`, `--amber`, `--green` with `-soft` backgrounds, and derived `-line` edges
  (45% mixes) for node rings and outlined pills. The top of the window carries the state faintly
  (`--wash-fail`, `--wash-pause`, `--wash-calm`).
- **Code.** `--num` (sky), `--str` (sand), `--kw` (violet) for values, strings and keywords.
- **Derived.** `--scrim` behind the palette and dialogs, `--mark-bg` for search hits, `--field`
  for input backgrounds, `--html-bg` (always paper) for sandboxed HTML.

Restraint rule: a screen at rest is neutral. Colour appears where something failed, waits, or is
live, and where the keyboard is.

## Typography

Mona Sans (variable width) for the interface, JetBrains Mono for data: code, SQL, paths, values,
times in mono contexts. Mono is never a costume for "technical" labels. Ligatures are off in code.
Numerals are tabular everywhere.

Six sizes, fixed in px (product UI, not fluid). Hierarchy comes from weight and colour more than size:

| Token | Size | Use |
| --- | --- | --- |
| `--fs-1` | 11 px | caps labels (palette groups, LLM roles, Agents days), badges, key caps |
| `--fs-2` | 12 px | meta: file:line, hints, small mono, toasts' fine print |
| `--fs-3` | 13 px | secondary text, mono data, header controls, menus' meta |
| `--fs-4` | 13 px | menus, sheets, notes, buttons: the secondary size, told apart by weight |
| `--fs-5` | 14 px | body: rows, the reading size |
| `--fs-6` | 16 px | the answer line, sheet and section titles, Agents numbers |
| `--fs-7` | 22 px | page title in the docs |

Line heights: `--lh-tight` 1.25 (titles), `--lh-snug` 1.4 (status), `--lh-ui` 1.5 (body),
`--lh-code` 1.65 (code and prose in docs). Weights: `--fw-regular` 400, `--fw-medium` 500 (labels,
buttons, emphasis in meta), `--fw-semibold` 600 (titles, names in the answer), `--fw-brand` 750 (the
word Glint only). Tracking: `--tr-display` -0.02em for 18 px and up, `--tr-tight` -0.01em for
names, `--tr-caps` 0.07em for uppercase labels. Titles widen Mona Sans slightly
(`font-variation-settings: "wdth" 104..108`); the brand uses 125.

## Layout

- **Grid.** Spacing is a 4 px grid: `--sp-1` 4 through `--sp-24` 96, with `--sp-0` (2 px) as the
  one hairline step for gaps between touching items.
- **Column.** The page is one column, 760 px wide (840 px from 1200 px), with a 24 px gutter (16 px
  at 560 px and below). The window usually runs at about 560 x 820 beside the editor.
- **The text column.** A row is padding (12), node (22), gap (12). `--col` is that sum; panes, the
  "showing N of M" line and separators start there, so a summary, its code and its stack share one
  left edge. The timeline spine runs through the centre of the nodes.
- **Controls.** Heights `--ctl-xs` 20 (pills, tags), `--ctl-sm` 28 (inline and secondary
  buttons), `--ctl-md` 32 (buttons, fields, header controls), `--ctl-lg` 36 (search, menu items,
  tabs), `--row-h` 36 (a timeline row). Icons are 16 px (`--icon`) and 12 px in nodes (`--icon-sm`).
- **Classic.** The optional Classic layout spans the window: `--side-w` (236) sidebar, the page
  in the rest, a `--rail-w` (280) facts rail on entry pages that drops under the page below
  1100 px. `--head-h` (56) is the header's height, for sticky offsets.
- **Narrow.** At 560 px and below the time column hides (the duration stays as a number), file:line
  and "read by" show on hover, focus or an open row, and secondary words in the status line drop.
  Key hints show only from 900 px.

## Elevation & Depth

Mostly flat and tonal: depth is a change of surface (`--bg`, `--surface`, `--hover`) and a
hairline. Shadows exist only for things that float, in three steps with a real offset and blur:

- `--e-1` a raised control: secondary buttons, the answer panel, the switch knob, quick actions on hover.
- `--e-2` a popover: menus and toasts.
- `--e-3` a modal: the command palette and confirm dialogs (over `--scrim` with a 3 px blur).

In dark theme `--e-2` and `--e-3` add a 1 px inner top highlight so floating surfaces read against
a dark page. Halos are separate tokens: `--halo-focus` (accent soft, around a focused field),
`--halo-error`, `--halo-pause` (around a waiting node), `--hairline`, `--ring-inset` (keyboard focus
inside lists, where an outer ring would be clipped).

## Shapes

Four radii: `--r-sm` 4 (key caps, inline code, tags, search hits), `--r-md` 8 (controls, rows,
code blocks, menu items), `--r-lg` 12 (cards, menus, sheets' groups, dialogs, the palette,
toasts), `--r-full` (pills, dots, nodes, switches). Borders are 1 px hairlines; key caps carry a
2 px bottom edge. No coloured side stripes on cards or rows.

## Motion

Short and exponential. Durations: `--d-press` 80 ms (a button giving under the pointer),
`--d-fast` 140 ms (hover and colour), `--d-base` 220 ms (popovers, toasts, chevrons), `--d-slow`
320 ms (a row opening), `--d-flash` 1 s (the spark when things turn quiet), `--d-pulse` 1.6 s
(offline breathing, spinners at half of it), `--d-fade` 2.4 s (a new row's wash fading),
`--d-delay` 60 ms (before dimming on navigation, so quick answers never flicker). Easings:
`--ease-out` (expo out) for things that arrive, `--ease-std` for state changes, `--ease-io` for
loops. `--press` is the press transform (scale .97).

Under `prefers-reduced-motion: reduce` the movement durations (`--d-press`, `--d-fast`,
`--d-base`, `--d-slow`) become 0 and `--press` becomes none; the spark, the arrival wash and the
offline pulse stop (a new row gets a thin accent ring instead), and spinners turn slowly.

## Components

Every interactive component has one set of states. Where a state does not apply it is left out.

| State | How it shows | Hook |
| --- | --- | --- |
| rest | quiet: ghost or hairline | |
| hover | `--hover` tint or a darker edge, text to `--text` | `:hover` |
| focus-visible | 2 px `--accent` outline, offset 2 (inset ring in lists and rows) | `:focus-visible` |
| active | `--press` scale, secondary gets the hover tint | `:active` |
| disabled | half strength, no hover, not-allowed cursor | `:disabled`, `aria-disabled` |
| loading | a 12 px spinner before the label | `aria-busy="true"` |
| selected | `--hover` tint (accent soft for toggles) | `aria-pressed`, `aria-current`, `aria-selected`, `.open` |
| error | red edge and red halo | `aria-invalid="true"`, `.err` |

- **Buttons.** `.btn` secondary (surface, `--line-strong` edge, `--e-1`), `.btn.primary` (ink fill:
  `--text` on `--bg`; one per line, the main action), `.btn.danger` (red text and red edge; asks
  first) and `.btn.danger-fill` (inside the confirm dialog only), `.link` (text button, 28 px),
  `.icon-btn` (32 px square), `.hbtn` (header and run head controls: ghost, icon first, label
  from 800 px), `.cmdk-btn` and `.search-btn` (the two hairline exceptions: jump and search read
  as fields), `.sec` (a section tab), `.cc` (copy inside code), `.twig` (call tree chevron), `.qa` (an event row's quick actions, one set moved to the row under the pointer).
  Async actions set `aria-busy` through `working(button, promise)`.
- **Fields.** Inputs, selects (`.sel`), textareas, the search box (`.search` with its scope
  select and esc key cap) and the path bar over big values (`.jpath`) share one edge: rest
  `--line-strong`, hover `--faint`, focus `--accent` with `--halo-focus`, error red with
  `--halo-error`, disabled at half. The switch (`input[role=switch]`) is off, on (`--accent`),
  hover, focus-visible and disabled.
- **Pills and tags.** Pills (fully round, 20 px) state something about the thing beside them:
  `.here` (this run), `.stale-note`, `.has-note`, `.read-by` (interactive), `.muted-chip`. Tags
  (`--r-sm`) count or name: `.kids`, `.set-badge`, `.ag-tool`, `.ag-fail` (interactive). Key caps
  (`kbd`) are mono 11 px with a deeper bottom edge.
- **Status lines.** `.say` with `.top` (18 px, one line more, primary action), `.fail` (red glyph
  and verb), `.pause` (amber), `.ok` (green), `.down` (glintd not answering, with the command),
  `.quiet` and `.back` (14 px, muted). "N more need you" (`.more-need`) folds the rest; the
  answer panel (`.answer`) is a raised card with Continue first and Stop apart.
- **Run head and menus.** `.run-switch` (title, meta, chevron that turns when open), `.sib`
  (previous and newer run), `.menu` (popover card, `--e-2`, a short pop in); its items are rows
  at the menu density (below): rest, hover, focus (inset ring) and current (tint, semibold name).
  `.menu.runs` leads with outcome glyph and time. No ancestor of an open menu takes opacity,
  filter or transform.
- **Rows.** One component for every list: `row()` in the script, `.r` in the stylesheet
  (`docs/design/row-component.md`). Slots: `.r-lead` (a `--node` box, so titles share a column),
  `.r-body` with `.r-title` and `.r-meta` (beside the title and shrinking first, or under it with
  `.r-stack`), `.r-trail` (time, duration, count, key cap), `.r-act` (controls of a row that is not
  itself a control; an interactive row's actions sit beside it in `.r-item`), and `.r-kids` (what
  opens under it, from the title's edge). Densities: regular (36 px, body size: events, hits,
  problems, sessions, fragile files), menu (36 px, 13 px: menus and the palette), `.r-dense`
  (28 px, mono: the code map and call graph). States come from attributes: hover tint, active
  deeper tint, focus-visible inset ring, `aria-current` / `aria-selected` / `aria-expanded="true"`
  (selected or open: the tint stays), `data-state="new"` (accent wash over `--d-fade`), `"muted"`
  (half strength), `"old"` (lead fades); `.r-fold` turns its chevron and is never selected;
  `lv-*` colours the lead. `.r-lines` splits a list with hairlines. Keys: in a list (Runs,
  Problems, Code, Agents) ↑↓ and j/k move between visible rows, Home and End jump; menus follow
  the WAI menu button; the palette keeps virtual focus.
- **Event rows and nodes.** `.entry > .r`: open also wraps the summary unless it is code. The
  `.node` on the spine carries the kind's icon;
  its ring and tint carry the level (`.lv-error`, `.lv-warn`, `.lv-pause` with a halo, `.lv-ok`) or
  the sender's colour (`data-color`). Durations draw as a small waterfall bar.
- **Panes.** What an open row shows, from the text column: value tree (`.tree`, with path bar and
  search marks), SQL (`.code` with bindings filled in, then `.kv` facts), exception (class,
  Copy for agent, source `.snippet` with the line in red, `.frames` with folder cut from the left),
  LLM (`.kv` usage, `.turn` per role), agent tool call (`.term` with head and output), table,
  notes from agents (`.note`), and the origin line.
- **Overlays.** The palette (`.palette`, `--e-3`, groups in caps, the selected option tinted), the
  confirm dialog (`dialog.confirm`), toasts (`.toast`, ink; `.toast.err` red for "Could not ...").
- **Navigation.** One frame for every place. The header is calm: brand, the project menu (the
  anchor), Live, the jump button (`.cmdk-btn`, ⌘K) and one `.more-menu` (Settings, Docs, Set up
  this Mac, Save diagnostics report, example run). Under the status line, the section bar
  (`.sections`, underline tabs `.sec` with `aria-current="page"`, sticky with a surface of its own
  once it sticks) moves between the project's views: Problems, Runs, Code, Agents. Settings and
  Docs open in the same frame, named at the bar's end (`.sec-page`, `.sec-name`) with a close
  button; esc or close goes back to the section you came from. Every place has a hash route
  (`#/project/<p>/<section>[/<run> | /map]`, `#/settings`, `#/docs/<id>`): back and forward work.
- **Views.** Every view (`.view`) has the same three parts: a `.view-bar` with its own controls or a
  `.view-sum` sentence (the run head, the Code view's `.seg` of `.vbtn` toggles, Agents' selects),
  its body. Explanations are not printed under a view: a `?` (`.help`, `helpNote()`) opens a card with the text, so the window reads at a glance and the why is one click away. Secondary toggles are pills
  (`.vbtn`); underline tabs belong to the section bar and to language tabs in the docs.
- **Cards.** `.set-group` and `.ob-card` are the one card style (surface, `--r-lg`, hairline rows
  inside); cards never nest.
- **Marks.** Where code is shown (stack frames, snippet headers, problem rows, the Code tree and call graph, diff and search paths), a file is named by the neutral file glyph `i-file` from the stroke set (12 px, faint). Language, framework and runtime brand marks (`svg.ti`, from `ui/tech_icons.py`) are used only where a run or process is named: the run head, the docs and first-run tabs. They are filled, muted, 14 px in a 16 px box, never in a status colour.
- **Help.** `.help` (`helpNote()`): a 28 px `?` that opens a card. Use it for the one-time explanation of a view or group; a line that changes a decision stays on screen.
- **Classic layout.** An optional frame (`ui.layout = "classic"`, `docs/design/classic-view.md`);
  every class starts with `cl-`. `.cl-side` (`--side-w`, groups `.cl-g` with caps `.cl-cap`, items
  `.cl-nav` with a neutral `.cnt` and a red `.bad` failure count, amber `.bad.warn` for pauses; a
  sideways strip below 860 px), the needs line `.cl-need` (`.pause`, `.down`, one per page, "N more
  need you" folds the rest), the list (`.cl-head`, `.cl-tool` with `.cl-search`, `.seg` filter pills
  whose count is `.c` neutral or `.n` red when every row it counts failed, `.cl-wrap` > `.cl-tbl`
  with sticky sortable headers and `aria-sort`, group rows `tr.grp`, `.cl-foot`), and the entry
  page (`.cl-crumbs` with Older/Newer, `.cl-dhead` > `.cl-title`, `.cl-msg`, `.cl-meta`, `.cl-acts`
  with one primary, `.cl-grid` of main and `.cl-rail` (`--rail-w`) of `.cl-facts`, `.cl-blk`
  sections, `.cl-tabs`, `.cl-kvt`, `.cl-wf` waterfall, `.cl-trail`, `.cl-caller`, `.cl-ans` for a
  pause). Cells: `.cl-st` (status, `--amber-ink` for 4xx), `.cl-meth` (small caps), `.cl-path`
  (mono), `.cl-loc`, `.cl-lvl`, `.cl-dur` (number and a `--bar-w` bar), `.cl-pill`, `.cl-tag`.
  Table text rests at `--ink-2` and goes back to `--text` under the pointer, in focus or selected;
  amber text on a wash or on `--code` uses `--amber-ink`. Row glyphs (a `.node` in `.cl-lead`) only
  in lists that mix kinds (Problems, Runs, Browser pages); language marks where a run or process is
  named. Mono only for code, paths, SQL and values. The panes inside a page are the window's own.
- **Key hints.** `.keys`: a translucent strip at the foot of wide windows.
- **Empty and loading.** `.empty` says what is missing and offers the way out; `.empty.loading`
  and `#setLoading` lead with the spinner.

## Do's and Don'ts

Do:

- Reach for a token: `--fs-*`, `--sp-*`, `--r-*`, `--e-*`, `--d-*` and `--ease-*`, and the colour
  roles. If no token fits, the design is asking a question; answer it in the token block, not in
  the rule.
- Start panes and anything under a row at `--col`.
- Show state with the attribute that already says it (`aria-busy`, `aria-pressed`,
  `aria-current`, `aria-invalid`), so the look and the accessibility tree agree.
- Keep one primary button per line, and put danger apart and behind a question.
- Check new work in `/gallery`, in both themes, and at 560 px.

Don't:

- Write raw px, hex, rgb or oklch, or ms in a rule or a `style=""` (local custom properties such as
  `--depth` are fine). `python3 ui/check_tokens.py` fails, and so does `cargo test`.
- Use the spark or the accent for decoration, or red, amber and green for anything but their meaning.
- Add shadows to things that do not float, or a coloured border thicker than 1 px on a card or row.
- Use mono for labels that are not data, or a display size anywhere but the answer and titles.
- Animate anything that does not show a change of state.

## Using the system

- **Tokens** live at the top of the `<style>` block in `ui/index.html`: scales in the first
  `:root`, colours and elevation per theme, derived colours and halos after them.
- **Enforcement.** `python3 ui/check_tokens.py` checks font sizes, weights and tracking, padding,
  margin and gap, radii, shadows, colours, durations and easings outside the token blocks, in the
  stylesheet and in `style=""` attributes of the markup and script. It runs in
  `cargo test -p glint-server` (`tests/ui_tokens.rs`).
- **Gallery.** glintd serves `/gallery`: every component in every state, drawn by the window's own
  renderers and stylesheet, with a Light, Dark and System switch (`?theme=dark` works too). Hover,
  focus and press are shown by copies of the stylesheet's own `:hover`, `:focus-visible` and
  `:active` rules keyed to `.is-hover`, `.is-focus` and `.is-active`, so the gallery cannot drift
  from the window.
- **Visual regressions.** `node docs/assets/gallery.mjs <glintd url>` writes
  `docs/assets/gallery/gallery-{560,1280}-{light,dark}.png`; `--check` compares a fresh capture
  with those pixel by pixel, writes `diff-*.png` and exits 1 when a snapshot moved more than 0.05%.
  After an intended change, run it without `--check` and commit the pictures.
