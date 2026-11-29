# One row for every list

Research and architecture for a single row component in `ui/index.html`, then the migration.
Line numbers refer to `ui/index.html` at `main` 1294718 (before this work). Earlier passes:
`ui-review-0.2.5.md` (row actions disagreed), `ux-distill-0.2.5.md` (third pass: "one anatomy for
all of them is not done yet").

## 1. Inventory

Every list in the window, what it is made of today, and what varies.

| List | Where (JS / CSS) | Markup | Target and keys | ARIA | States | What varies |
| --- | --- | --- | --- | --- | --- | --- |
| Events in a run | `rowHtml` 3059–3075, `entries` 3080–3142, `placeQa` 3211; CSS 620–711 (`.entry`, `.row`, `.sum`, `.rmeta`, `.right`, `.node`, `.dur`, `.twig`, `.qa`) | `li.entry > button.row` + `.twig` (abs.) + `.qa` (moved in) + `.detail` | whole row toggles the pane; j/k and ↑↓ move (`moveRow`), ←→ fold a call tree, `o` open in editor, `m` mute, ⌘C copy | `button[aria-expanded]`, `aria-label` + `aria-describedby` (hidden description) | hover, active, focus ring, open (tint, wraps, top-aligned), new (accent wash), muted (half), level `lv-*` on node/tag/bar, child (indent + guide line), has-loc | node (kind icon, level ring), tag/lead/body, note pill, `+N` folded, read-by pill, file:line, duration bar, time; nesting depth |
| Search hits | `hitList` 3173–3191 | `li.entry.hit > button.row` | row opens the event in its run; j/k shared with events | `aria-label` | as events, no open | node, summary, run name (`.hit-run`), relative time |
| Problems | `probRow` 3007, `probGroup` 3018, `drawProblems` 3024; CSS 540–609 | `li.prob > button.prob-row` (grid icon/body/go) | whole row opens the latest occurrence; Tab only (no arrows) | `aria-label` | hover, focus, old (faded glyph), new tag | glyph (x / check), title (2-line clamp), meta (file, count, age), go icon on hover |
| Findings | `fRow` in `drawProblems` 3034 | same as problems; `div.prob-row` when not openable | as problems | as problems | as problems | mono title |
| Run menu | `runHead` 2609–2637; CSS 455–478 | `button[role=menuitem]` in `div.pm-group[role=group]`, grid 15px/6ch/1fr/auto | WAI menu button: ↑↓ wrap, Home/End, Esc returns, Tab closes | `menuitem`, `aria-current`, roving tabindex | hover, focus, current (tint + semibold) | outcome glyph, time, name with run mark, state |
| Project menu | `projRow` 2764, `projGroups` 2773; CSS 482–495 | `div.pm-row[role=none]` > `button.pm-main` + 3 `button.pm-act` | as run menu | `menuitem`, `menuitemcheckbox` for pin/hide | hover, focus, current, error dot | dot, name, state (stacked), age; pin/hide/clear actions; fold heads (`.pm-fold`) |
| More menu | `moreMenu` 2967, `updateItems` 2977; CSS 189–200 | `button[role=menuitem]` grid icon/1fr/auto | as run menu | `menuitem` | hover, focus, current, busy, accent "update" | icon, label, key cap |
| ⌘K palette | `drawPalette` 4491; CSS 856–871 | `li[role=option]` flex | combobox + `aria-activedescendant`; ↑↓ Enter Esc in the input | `option`, `aria-selected`, `aria-keyshortcuts` | hover, selected | icon, label, key + word or hint |
| Agent sessions | `agSessions` 4124; CSS 610–611 | `div.ag-ses > p.ag-line` × 2, an "Open" link | the link opens; chips open events | none | none | title, when · events, Open, shown-events chips |
| Fragile files | `frRow` 4170; CSS 980–1000, 1054–1062 | `li.fr-row` grid 40px/1fr/128px | buttons inside (Last failure, open) | `aria-label` on why list | failing (red score) | score, path, bar, first reason + fold, actions |
| Code map | `cmDir` 4211, `cmList` 4217; CSS 1003–1029 | `li.cm-dir > details > summary`, `li.cm-file > button.cm-f` (`all: unset`) | click toggles; Enter/Space native | `aria-expanded` on files | hover, focus, open, level dot | chevron or dot, name, level badge, reason, count; tree indent lines |
| Call graph functions | `cgHtml` 4244; CSS 1041–1053 | `li.cg-fn > button.cg-f` | click toggles `.cg-io` | `aria-expanded` | hover, focus (outline, not the inset ring), goal (accent wash) | name, :line, failed badge, warning, ← n · → n |
| Settings rows | `drawSettings` 4336; CSS 937–951 | `div.set-row` label + control | form controls | native | locked | a label and one control: a form, not a list |
| Status lines | `failLine` 2526, `pauseLine` 2538; CSS 352–399 | `div.say` glyph/text/actions | buttons inside | `role=status` on the container | top, fail, pause, ok, quiet | the answer: large type, actions inline |

Counted: **8 separate row implementations** for lists (event/hit, problem/finding, menu item with
four grid templates, palette option, agent session, fragile file, code map entry, call graph
function), **147 lines of CSS** in rules that style a list row (counted as in §6), **four focus treatments** (inset ring, inset ring plus tint,
outline offset -2, outline offset 2), and **three hover tints** spelled out separately in each list.

## 2. How established systems model a row

- **UIKit `UITableViewCell` / `UIListContentConfiguration` (iOS 14+).** A cell is a content
  configuration with fixed slots: image, text, secondary text, accessories (disclosure,
  checkmark, detail button), and a background configuration that reacts to states
  (`highlighted`, `selected`, `focused`, `disabled`) in one place. Variants are styles
  (`cell`, `subtitleCell`, `valueCell`, `sidebarCell`), not new cell classes. *Adopt:* slots by
  name, state appearance computed once from attributes, layout variants as a modifier.
- **SwiftUI `List` rows.** A row is whatever view you put in, but the list owns selection,
  separators (`listRowSeparator`), insets (`listRowInsets`) and the swipe/hover actions. *Adopt:*
  the container decides separators and insets; the row decides content.
- **AppKit `NSTableView` / `NSTableCellView`.** `imageView` + `textField` slots, row size
  styles (small, medium, large, custom) and the row view (`NSTableRowView`) drawing selection and
  emphasis separately from the cell. Source-list style indents with `indentationPerLevel`.
  *Adopt:* density as a size style; selection drawn by the row, not by each list; nesting as
  indent per level.
- **GitHub Primer `ActionList`.** `ActionList.Item` with `LeadingVisual`, the label,
  `Description` (inline or block), `TrailingVisual` and `TrailingAction`; variants `inset`/`full`,
  `showDividers` on the list, `selectionVariant` single/multiple, and the same item used in
  `ActionMenu` (role menuitem) and `NavList` (aria-current). *Adopt:* the slot names nearly
  one to one (lead, title, meta inline or stacked, trail, actions), dividers as a list option, one
  item for list, menu and navigation, with the role given by the container.
- **Radix / shadcn.** `DropdownMenu.Item`, `Command.Item` (cmdk) and `Select.Item` share
  `data-highlighted`, `data-disabled`, `data-state="checked|open"` attributes; styling keys off
  those, and keyboard focus is roving (menus) or virtual (`aria-activedescendant` in cmdk).
  *Adopt:* state as attributes, not classes; two focus models: real focus for lists and menus,
  virtual focus for the palette.
- **VS Code list and tree widgets.** One `ListView` renders fixed-height rows from templates;
  focus and selection are separate (focused row ring, selected row tint); trees indent by
  level with guides (`renderIndentGuides`) and twisties; type-ahead and arrow navigation are owned
  by the widget, not by each view. Rows are virtualised and reuse DOM. *Adopt:* focus ring and
  selection tint are different signals; indent guides and twisties are slot content of the tree;
  keyboard is a container rule.

What none of them do: invent a new row type for a different trailing element. Trailing
content (a value, a time, a badge, a chart) is always slot content.

## 3. Architecture

### Render function

```js
row({ tag = "button", cls, attrs, lead, title, meta, trail, act, stack, dense, state })
```

returns one string, the row element. Slots are HTML strings, empty slots are left out:

```
<button class="r [r-stack] [r-dense] cls" data-state="…" attrs>
  <span class="r-lead" aria-hidden="true">lead</span>
  <span class="r-body"><span class="r-title">title</span><span class="r-meta">meta</span></span>
  <span class="r-trail">trail</span>
  [<span class="r-act">act</span> only when the row is not itself a control]
</button>
```

- **tag**: `button` (events, hits, problems, menus, sessions, code map files and functions),
  `summary` (code map folders), `li` (palette options, virtual focus), `div` (a fragile file:
  not one target, it holds its own controls).
- **actions** of an interactive row are siblings, never nested in the button: the caller puts
  them after the row inside the item (`.r-item`, a flex line): project menu pin/hide/clear, the
  event quick actions. A non-interactive row (`div`) carries them in `act`.
- **children**: what opens under a row (event pane, call graph, code map detail, session
  chips) goes after the row as `.r-kids`, starting at the title's left edge (`--col` at regular
  density) so a summary, its pane and its stack share one edge.
- **lead** is a fixed box, `--node` wide at regular density, so every title in Runs, Problems
  and the menus starts on the same column. A wider lead (the fragile score) grows the box.
- **title** ellipsises on one line; `stack` lets it wrap to two (problems) and puts `meta` under
  it; otherwise `meta` sits to the right of the title and shrinks first (flex-shrink 1000), the
  trail never.

### Modifiers

| Modifier | Values | Effect |
| --- | --- | --- |
| density | regular (default, 36 px, body size), `menu` (36 px, 13 px, 4 px vertical padding; menus and palette), `r-dense` (28 px, mono 13; trees) | min-height, padding, gap, lead width |
| layout | inline (default), `r-stack` | meta beside or under the title; stacked rows align top |
| state | `aria-current`, `aria-selected`, `aria-expanded="true"` (selected or open); `data-state` tokens `new`, `muted`, `old`, `goal` | one tint for selected and open; new is the accent wash; muted half strength; old fades the lead; goal the accent wash that stays |
| level | `lv-error`, `lv-warn`, `lv-pause`, `lv-ok` on the row or its item | colours the lead (glyph, dot, node), never the row |
| fold | `r-fold` | a disclosure head: chevron turns, no selected tint |
| level of nesting | `--depth` on the item | indent per level; guide lines are the tree's own |

### One look for every state

```
.r:hover            --hover tint            (interactive rows only)
.r:active           --line tint
.r:focus-visible    --ring-inset             (every list; no outlines)
selected/open       --hover tint stays; current menu item's title semibold
[data-state~=new]   accent wash fading over --d-fade (a thin inset ring when motion is reduced)
[data-state~=muted] opacity .5, .8 on hover
disabled            half strength, no hover
```

### Keyboard per container role

| Container | Model | Keys |
| --- | --- | --- |
| list (Runs, hits, Problems, Code) | real focus, one tab stop per row | ↑↓ and j/k move to the next visible row of the same list, Home/End jump, Enter/Space activate (native button), ←→ fold where a row has children (call tree); Escape leaves search |
| menu (run, project, more) | WAI menu button, roving tabindex | unchanged: ↑↓ wrap, Home/End, Escape returns focus to the button, Tab closes |
| combobox (palette) | virtual focus, `aria-activedescendant` | unchanged: ↑↓ Enter Escape in the input |
| tree (code map) | real focus | ↑↓ move as a list; Enter/Space open and fold (native `summary` / `aria-expanded` button) |

Arrow keys in Problems and Code are new: before, those lists were Tab only.

### What stays specific (slot content, not row types)

- event node on the timeline spine, its level ring and colour (`.node` in `lead`);
- the call-tree twisty (`.twig`, absolute, outside the row so it never steals the row's click)
  and the indent guide (`.entry.child::before`);
- the duration waterfall (`.dur` in `trail`), file:line that shows on hover (`.loc` in `meta`),
  the read-by pill;
- the fragile score, the split bar and the folded reasons (`lead` and `meta` of a `div` row);
- level badges, counts and `← n · → n` in the code map (`meta`, `trail`);
- key caps and hints in menus and the palette (`trail`).

### Not migrated, on purpose

- **Settings rows** are a form: a label and one control, two columns. A row with a lead, title
  and trail would hide that the control is the point.
- **Status lines** (`.say`) are the answer, set larger than any row, with actions inline; the
  first line is the one place large type is allowed (DESIGN.md "Answer first").
- **Pause answer panel** is a card with a field, not a list.

## 4. Migration plan

1. Add the token-only CSS block `.r …` next to the timeline rules and the `row()` function next
   to the other small renderers.
2. Events first (hottest path): `rowHtml` builds through `row()`; `.row` hooks in JS become `.r`
   (`moveRow`, the click handler, focus restore, `placeQa`, the read-by pill, the gallery);
   `data-act`, `data-id`, `aria-expanded`, `aria-label`, `aria-describedby` unchanged. Measure.
3. Search hits through the same call.
4. Problems and findings: `r-stack` rows in an `ol.r-lines`.
5. Menus: run, project (item + actions in `.r-item`), more; palette options as `li.r`.
6. Agent sessions: the whole row opens the session (the "Open" link is gone, the row is the
   target); the chips become `.r-kids`.
7. Fragile files (`div.r.r-stack`), code map folders and files, call graph functions (`r-dense`).
8. Generic list keys (↑↓ j/k Home End) for every list container.
9. Delete the replaced CSS; update the gallery samples; DESIGN.md Components.

## 5. Risks

- **Event render time.** 20k events stored, 500 rows drawn at a time, cached per row signature.
  The row adds one wrapper (`.r-body`) per row. Budget: draw plus layout of 500 rows under
  100 ms, and no slower than before by more than noise.
- **Hooks.** `data-act`, `data-id`, `data-run`, `data-proj`, `data-pact`, `data-pfold`,
  `data-i`, `data-path` and every role and aria attribute stay as they are; only class names
  change, and every JS selector on the old classes is replaced in the same commit.
- **Stacking contexts.** No ancestor of an open menu gets opacity, filter or transform; menu
  rows carry no transform (the `--press` scale is not used on rows).
- **Spine alignment.** The spine is drawn at `--sp-3 + --node/2`; the row keeps a `--sp-3` left
  padding and the lead a `--node` box, so nodes stay on it.
- **Narrow windows.** At 560 px and below the event meta hides at rest and the time column goes;
  the row keeps those rules keyed to the event list only.

## 6. Measured

Same sandbox glintd and data before and after (e2e examples, a failing `node --test` run, a
handled error, and a 5,000-event `bench` run), Chrome in the desktop app's browser pane.

| | Before (main 1294718) | After |
| --- | --- | --- |
| Row implementations for lists | 8 (12 counting the four menu grid templates) | 1 (`row()`, modifiers `r-stack`, menu density, `r-dense`, `r-fold`) |
| Lines of CSS in rules that style a list row ¹ | 147 | 116, of which 59 are the shared block |
| Whole stylesheet | 1,123 lines | 1,107 lines |
| Focus treatments on list rows | 4 (inset ring, ring + tint, outline -2, outline +2) | 1 (inset ring) |
| Lists with arrow-key movement | Runs only | Runs, Problems, Code (fragile files, code map), Agents sessions |
| Open the 5,000-event run: draw + layout of its 500 rows, median of 7–9 ² | 54 ms (49–78) | 53 ms (47–58) |
| Problems (9 rows, groups as left): draw + layout, median ² | 4.3 ms | 2.0 ms |

¹ Lines of every stylesheet rule whose selector names a row (`.prob*`, `.row`, `.entry`, `.sum`,
`.rmeta`, `.right`, `.menu button`, `.runs …`, `.pm-*`, `.palette li`, `.fr-row/score/path/acts`,
`.cm-f`, `.cm-dir > details > summary`, `.cm-name/n/why`, `.cg-f/fn/ln/n`, `.ag-ses`, `.hit-run`,
and after the change `.r` and `.r-*`). Pane, node, duration-bar and twisty rules are counted
neither time.

² `performance.now()` around `draw()` followed by a forced layout (`document.body.offsetHeight`),
with the row cache cleared each time, so every row is built and laid out again. The full open of
the run through the hash (fetch included) was also timed with a MutationObserver, but the
one-second "N s ago" timer mutates the DOM, so those numbers (0.6–1.7 s, network bound) say
nothing about rows and are left out. Nothing measured is over 100 ms; the 500-row cap stays.

## 7. Looked at, and what is left

Looked at in the browser pane, 480 × 900 and 1280 × 800, dark and light: Problems (groups open),
a failing run with an event open, the run menu (also with glintd stopped: the menu stays opaque
and above the dimmed list), the project menu, the ⌘K palette, Code (fragile files and the code
map with a file opened), and the gallery (rows in every state, menus, palette, fragile, code map,
call graph, agent sessions). Keys checked: j/k, ↑↓, Home, End and Enter in Runs; ↑↓ and Escape
in the run menu; ↑↓ and Escape in the palette; j/k, Home, End in Problems.

Left, and why:

- **Settings rows and status lines** stay their own (a form and the answer, see §3).
- **Event quick actions** stay one absolutely placed set (`.qa`) moved to the row under the
  pointer instead of the `.r-act` slot: one set per row cost as much layout as the rows.
- **Fragile "+N" reasons** still wrap to their own line when the first reason is long; that is
  the reasons list, not the row.
- **The test-run note and the compare table** are not lists of rows (a note with links, a table).
- Folded group heads in Problems (`.prob-group > summary`) are section heads, not rows.
- Changes beyond look: palette options keep to one line (they wrapped at 480 px); an agent
  session is one target (its "Open" link is gone); the gallery's problem sample no longer passes
  the list index as "expected".
