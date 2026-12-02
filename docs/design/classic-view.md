# Classic view: an optional second layout

Status: shipped as an optional layout (see "As built" at the end); Answer first stays the default.
Mockup: [`classic-view.html`](classic-view.html). Open it in a browser. It is self-contained: fake
data, the Glint tokens copied from `ui/index.html`, and a Light/Dark switch in the dashed ribbon at
the top.

## Why

People coming from ordinary log trackers find the answer-first window hard to read. They expect a
list per entry type, a table they can sort and filter, and a page for each problem. This is an
**optional** layout for them. Answer first stays the default and stays as it is (PRODUCT.md
principle 0).

## What the familiar tools do

- **Laravel Telescope:** a left sidebar of entry types (Requests, Commands, Schedule, Jobs,
  Exceptions, Logs, Queries, Models, Events, Mail, Cache, Redis, HTTP Client…), then one table per
  type with a few fixed columns (Requests: verb, path, status, duration, happened), then a detail
  page per entry with tabs for payload, headers, session and response, plus related entries from the
  same request (queries, logs, exceptions). Exceptions are grouped, with an occurrence count.
- **Spatie Ray:** one live feed with no tables. Each entry has a colour and a label, and filters
  narrow the feed by colour or type. Screens split the feed. It is close to Glint's own timeline.
- **Sentry:** an issue list (events grouped by fingerprint) with events, users, first and last seen,
  and a page per issue: the stack trace with source context, breadcrumbs (what happened before),
  tags, the request, then the list of occurrences.

The Classic view takes Telescope's frame (sidebar, then table, then page) and Sentry's issue page.
Ray's live feed is already what Answer first does.

## What the mockup shows

- **Switch:** the layout is a setting, so the header stays the window's own. It switches from the
  More menu (⋯, "Switch to Answer first"), the ⌘K palette (Window group) and Settings. The mockup also
  has an `Answer first | Classic` switch in its dashed ribbon, for showing both. Both layouts read the
  same events; the mockup's Answer first is a cut-down copy of today's window.
- **Sidebar:** 11 places in four groups: Needs you (Problems, Pauses), Activity (Runs, Exceptions,
  Logs, Queries, Outgoing HTTP, Values, LLM calls), Project (Files, Agent sessions), Glint (Settings,
  Docs). Requests, jobs, test runs and browser pages are kinds of run, so they are filters of Runs, not
  places of their own: picking Requests shows the requests table (status, method, path, queries,
  duration) at `#/c/requests`, and a request page's Back returns there. Each type has a count and, when
  something failed, a red ✕ count (an amber ⏸ count for pauses). Below 860 px it becomes a strip that
  scrolls sideways.
- **Icons:** in lists that mix kinds (Problems, Runs, Browser pages) every row leads with its kind's
  glyph from the window's own set (`k-*`, `i-*`), ringed red or amber by its level, as on the window's
  event rows. One-kind tables have no lead glyph: it would repeat on every row and its ring would
  repeat the status column. Sidebar items, buttons, menus and the palette keep their icons. Language and framework marks
  (`t-wordpress`, `t-php`, `t-react`, `t-vite`, `t-javascript`, `t-chrome`) appear where a run or
  process is named, as `DESIGN.md` says: run titles, file names, the Side and Browser columns, the
  request head and the Where panel.
- **Group by request:** Exceptions, Logs, Queries, Outgoing HTTP and Values have a "By request"
  toggle. Each request becomes a header row (status, method, path, time, duration, count) with its
  entries under it. Entries outside any request (cron, CLI, the browser) go last. The header opens
  the request, its chevron or ←/→ folds it.
- **Table per type:** time, status, method/path, queries, duration (number plus a small bar), and
  columns per type (Logs: level, channel; Queries: SQL, rows, caller). Search (`/`), filter pills
  with counts (the window's `.seg` of `.vbtn`, no track, neutral count `.c` beside the window's red
  failure count `.n`), a time range, Follow new, and column sorting. The whole row opens the entry
  (⌘-click or middle-click opens a new tab). Back returns focus to the row you opened and keeps
  its place on screen. "Showing N of M · Clear" appears only while a search or filter hides rows.
  Keys are the window's: `j`/`k` move, `↵` opens, `/` searches, `p` `r` `f` `g` go to Problems,
  Runs, Files and Agents, `e` shows the failure, `a` copies it for the agent, `c` answers a pause,
  `[`/`]` step to the older or newer entry on a detail page, `⌘K` jumps, `,` and `?` open Settings
  and Docs, `esc` goes back.
- **Exception page:** class and message, failed pill, times and runs, first and last seen,
  "read by Claude Code". One primary action, Copy for agent. Then the stack with source and the line
  in red. Clicking a frame shows its source, and the fold opens the 9 WordPress frames. Then values
  in the failing frame (`$raw = "1,250"`, a string), who passed the bad value (code index), what ran
  before it in the same request, the request (with Replay), and the occurrences. A side panel holds
  where it ran and what to do next (compare with the last good run, write a test).
- **Request page:** status, method, path, time, duration, memory. For a failed request, the
  exception is one line above the tabs with Open exception. The primary action is Compare with last
  good, then Copy as curl and Replay. Tabs: Request (headers, payload, route), Response, Queries,
  Logs, Timeline (waterfall). Arrow keys, Home and End move between tabs.
- **The answer stays:** one line across the top of every Classic page names the newest failure,
  with Show and dismiss; anything else that needs you folds into "N more need you" and folds back when
  you move to another page. Principle 0 still holds in Classic, in one line instead of a
  headline.
- **Feedback and states:** every action answers with the window's ink toast. The dashed ribbon
  switches the mockup between Live, Loading (skeleton rows) and glintd down (an amber "Not
  recording" line with Start glintd, the tables dimmed, Live in the header turns to Offline).

### What Answer first has, and where it is in Classic

| Answer first | Classic |
| --- | --- |
| Status line: failure, pause with Continue/Stop, glintd down, "N more need you", Dismiss | The needs line over every page: failure (Show `e`, Dismiss), pause (Answer `c`), "N more need you" unfolds the rest, glintd down with Start glintd |
| Answer panel of a pause | Pauses list and a pause page: question, what it sent, where it waits, Continue with a value (↵), Stop apart (asks first) |
| Problems, with handled, expected in tests and findings groups | Problems table with filters New, Ongoing, Handled, In tests, Findings (N+1, slow SQL, slower than usual, flaky) |
| Runs: run list, run head, previous and newer runs, Compare, Replay, Copy as curl, Copy as test, read by | All runs table (requests, scripts, jobs, tests, browser pages, read by), a page per run, Older/Newer (`[` `]`), Compare, Replay, Copy as curl, Write a test |
| Event rows and their panes (exception, SQL, log, value, LLM, HTTP, table…) | A table per kind and a page per entry; the request page and exception page carry the panes |
| Code: fragile files, Code map, call graph | Files: Ranked (failures, slow SQL, changes, callers, last failure) and Code map (folders with totals), a file page with failures here, slow queries and the call graph, Open in editor (`o`) |
| Agents: sessions, stats, reads | Agent sessions with a summary line (sessions, tool calls, Glint reads, failures told) and a Glint reads column |
| Header: project menu (pin, hide, Elsewhere), Live, ⌘K palette, More menu | The same header: project menu with pin and hide, Live (Offline when glintd is down), ⌘K palette (Needs you, Go to, Runs, Actions, Editor), More (Settings, Docs, Set up this Mac, Report a problem, example run, version) |
| Settings, Docs | The same pages, from the sidebar, the More menu, `,` and `?` (the mockup shows a toast) |

Not in the mockup, and the same as in Answer first if this ships: search across all projects in the
palette, muting a label (`m`), Load older, the setup nudge, and the test-run note (the Test runs
list and the In tests filter carry it).

### Type

Mono is for code, paths, SQL and values. Status codes, HTTP methods (small caps), times and
durations use Mona Sans with tabular numerals, so a table has one mono column (the path or the
query) instead of four.

### UX rules applied

Each fact appears once, where it is acted on. The time range is no longer repeated in the title,
the sort order no longer in a subtitle (the Time header shows it), the project no longer in the
side panel (the header names it), the file:line no longer in the exception's meta line (the stack
header has it), the query count no longer in the request's meta line (the Queries tab has it), and
the exception no longer as a sixth tab. At most three actions are in sight per context, with one
primary. Every control that looks clickable does something. Lists keep focus and scroll position
on the way back.

## Audit, 2026-12-02

Every screen was checked at 1280 px and 560 px, in light and dark: Answer first, Problems,
Pauses and a pause, All runs and a run, Requests and a request, Jobs, Test runs, Browser pages,
Exceptions and two exception pages, Logs (flat and by request), Queries and a query, Outgoing HTTP,
Values, LLM calls, Files (ranked, map) and a file, Agent sessions, the palette, both menus, and the
Loading, glintd down and empty-search states. A script measured contrast of every text node against
its real background, accessible names, page overflow, headings and duplicate ids on each screen;
screenshots covered the rest.

| Dimension | Score | Note |
| --- | --- | --- |
| Accessibility | 3 | WCAG AA contrast on every screen in both themes after the fixes; names, roles and keyboard paths in place. No screen reader was run. |
| Performance | 3 | Tables render every row; a real build needs paging or a virtual list past a few hundred rows. |
| Theming | 4 | Window tokens only, plus five proposed (`--side-w`, `--rail-w`, `--bar-w`, `--ink-2`, `--amber-ink`). |
| Responsive | 3 | No overflow at 560 px; tables drop columns, long paths are cut. Touch not tested. |
| Integrity | 3 | Reads as the window: its rows, nodes, pills, panes, status lines and keys. |
| **Total** | **16/20** | Good |

Found and fixed:

- **P1 contrast.** Key caps faded with opacity (3.3:1 in the sidebar, 3.95:1 on buttons); amber
  text on its own wash and on `--code` (4.3:1: pause line, waiting pills, 4xx in group headers);
  neutral counts in a pressed filter (4.4:1); `undefined` in value trees (4.4:1). Key caps now keep
  full colour, amber text uses `--amber-ink` (5:1), the rest moved to `--muted`. The amber finding
  applies to Answer first too: its `.pill.warn` and pause verb use the same token.
- **P1 Answer first was wider than the window** (1820 px in a 1400 px window) because of its wash;
  the wash is now exactly the window's width and the page clips sideways overflow.
- **P2 Problems mixed findings among failures.** Default order is now failures, then failures in
  tests, handled errors, findings (PRODUCT.md principle 1). Rows have two lines, class and message,
  so the message is no longer cut after a few words.
- **P2 The file page repeated one failure five times.** It now lists problems with a count, and
  callers or callees that are files in the index link to their file page.
- **P2 Structure.** Answer first had no `h1`; sidebar captions were `h2` headings ahead of the page's
  `h1` (now group labels); `/` and `·` separators were read aloud (now hidden); tabs and panels did
  not name each other (now `aria-controls` and `aria-labelledby`); pin and hide in the project menu
  were out of reach of the arrow keys (now menu items).
- **P3** Follow new is gone where nothing streams (Files, Agents); code-map folder counts say
  "files"; a request's handler breaks at `\` and `::`, not mid-word; the request head text takes the
  room the actions leave.
- **False positive.** Colours that looked stuck mid-change in earlier screenshots came from the
  preview pane being hidden, where transitions do not run; nothing in the page.

Left as is: the search field's 22 px input sits in a 32 px label that focuses it (the target is the
label); the read-by pill on a request wraps to its own line at 1280 px.

## How the switch would work

- **A setting, default unchanged.** Add `ui.layout: "answer" | "classic"` to `GET/PUT /v1/settings`
  with default `"answer"`. Settings shows it under Window, and the header switch writes the same
  value. glintd runs per OS account, so a value stored there is per-user. The Tauri window and a
  browser tab stay in sync without browser storage.
- **Routes.** Classic gets its own routes next to today's:
  `#/project/<p>/classic/<type>` and `#/project/<p>/classic/<type>/<id>`. Back and forward work.
  Links from one layout can open the other: Answer first's Show can open the exception page, and the
  palette's "Answer first" item switches back.
- **One renderer set.** Classic reuses the window's panes (snippet, frames, tree, code, kv, LLM
  turns) inside a different frame. Only the sidebar, the table and the page frame are new. That
  keeps the gallery and `check_tokens.py` covering both layouts.

## Where the data comes from

| Classic place | Endpoint today | Gap |
| --- | --- | --- |
| Issues | `GET /v1/problems` (signature, count, first/last) | state new/ongoing/handled is derived; "handled" comes from `meta.handled` |
| Requests table | `GET /v1/runs?project=` (run kind `request`) | needs a `kind=` filter, plus status, method, path and duration on the run row (root `core.measure` holds `payload.request`) |
| Jobs, Test runs | `GET /v1/runs` (kind `job`), `GET /v1/tests` | same `kind=` filter |
| Exceptions | `GET /v1/events?kind=core.exception` | none |
| Logs | `GET /v1/events?kind=core.log&level=` | level filter is a minimum; "only warnings" needs an exact match |
| Queries | `GET /v1/events?kind=sql.*` | sort by duration is server-side only by id today |
| Outgoing HTTP, Browser | `GET /v1/events?kind=…` (HTTP client and browser kinds), `/v1/runs?trace=` | none |
| Values | `GET /v1/events?kind=core.value` | none |
| LLM calls | `GET /v1/events?kind=llm.call` | none |
| Agent sessions | `GET /v1/agents/sessions` | none |
| Sidebar counts | none | new `GET /v1/counts?project=&since=` (count per kind and failures), or the UI counts one page client-side |
| Search box | `q=` (FTS5) on `/v1/events` | none |
| Live rows | `GET /v1/stream` with the same `Query` | none |
| Exception page | `/v1/events/{id}`, `/v1/source`, `/v1/graph/failure`, `/v1/agents/reads` | none |
| Request page | `/v1/events?run=`, `/v1/replay` (curl), `/v1/runs/diff`, `/v1/testgen` | none |
| Findings line (N+1) | `GET /v1/findings` | none |

## Open questions

1. **Default for new users.** Should first run ask once ("I'm used to Telescope/Sentry"), or stay
   on Answer first and only offer the switch?
2. **Narrow window.** At ~560 px beside the editor the table drops columns (the method moves into
   the path cell) and long paths are still cut. Is
   Classic meant for a full window only, with the narrow window falling back to Answer first?
3. **Server-side sort and paging.** Sorting a type by duration over all events needs a `sort=`
   parameter on `/v1/events`. Should it be added, or should Classic sort the loaded page only?
4. **Requests from runs or from events.** A request is a run (root `core.measure`). Should the
   table read `/v1/runs` with new columns, or a new projection of root events?
5. **The answer line in Classic.** Keep the red line on every page, or show it only when the
   failure is newer than what is on screen?
6. **Type list.** Fixed, or built from the kinds that actually arrived (an unknown `x-*` kind gets
   its own entry with a JSON column)? Invariant 3 suggests the latter.
7. **Agents and MCP.** Should MCP replies link to Classic pages when the user's layout is Classic?
8. **New tokens.** `--side-w`, `--rail-w`, `--bar-w`, `--ink-2` and `--amber-ink` would join the token block if this
   ships. `--ink-2` is table text at rest, a mix of `--text` and `--muted` (14:1 in light, 12.7:1 in
   dark against `--surface`). The row under the pointer, in focus or selected goes back to `--text`.
   Should Answer first's lists use it too?

## As built, 2026-12-02

In `ui/index.html` (functions `cl*`, classes `cl-`), with `ui.layout` in `glint-core::config`
(`answer` | `classic`, default `answer`, `GLINT_UI_LAYOUT`) served by `GET/PUT /v1/settings`.

- **Switch.** ⋯ ("Switch to Classic" / "Switch to Answer first"), ⌘K (Window group) and Settings,
  Window, Layout. No switch in the header. The browser keeps a copy of the choice so the first paint
  uses it; glintd's value wins once it answers.
- **Routes.** `#/project/<p>/classic/<type>[/<id>]` with `problems`, `pauses`, `runs`, `requests`,
  `jobs`, `tests`, `browser`, `exceptions`, `logs`, `queries`, `http`, `values`, `llm`, `files`,
  `agents`, plus `events/<id>` for any event (a finding, a row of a run). An address of the other
  layout opens the same place in this one (Problems ↔ problems, a run ↔ its run or request page,
  Code ↔ Files, Agents ↔ Agent sessions), so old links and back past a switch keep working.
- **Data.** One fetch per bucket when a project opens: `/v1/runs` (500), root `core.measure`
  events (request status, method, path, queries, duration), `core.exception`, `core.log`, `sql.*`,
  `http.request` + `x-wp.http`, `core.value`, `llm.call`, `ctl.pause` (500 or fewer each),
  `/v1/agents/sessions`, `/v1/fragile` (cached first, the full index when Files opens), plus the
  window's own `/v1/problems`, `/v1/findings`, `/v1/ctl`. Counts, filters, search and sorting run
  on what loaded; the stream marks buckets dirty and they are asked again at most every 1.5 s.
  Agents' own events stay out of the activity tables (they are in Agent sessions).
- **Pages.** Exception (the window's exception pane for stack and source, values of the failing
  frame, who passed the bad value from `/v1/graph/failure`, what ran before in the same run, the
  request with Replay, occurrences, Compare with last good run, Write a test), request (Request
  with the window's replay box, Response, Queries, Logs, Timeline; Compare, Copy as curl, Replay),
  run (its events, Compare), pause (Continue with a value, ↵; Stop asks first through the window's
  dialog), file (problems here, slow queries, used by / uses / functions from `/v1/graph`, Open in
  editor `o`), and any other event (the window's pane for its kind). The comparison is the window's
  (`diffHtml`, shared with the run view).
- **Left out for now.** Muting a label (`m`), Load older beyond the first page of each type, search
  across all projects (⌘K still searches what events say everywhere), the setup nudge and the
  test-run note in Classic, answer-time "read by" pills in tables, a virtual list (tables draw the
  first 500 rows and say how many more), and a type per unknown `x-*` kind (open question 6).
- **Server follow-ups** (the client does these today over what it loaded):
  1. `GET /v1/runs?kind=` and, per request run, status, method, path, duration and query count on
     the run row, so Requests needs no second fetch of root measures.
  2. `GET /v1/counts?project=&since=`: per kind and failed, for the sidebar beyond the first page.
  3. `sort=` (duration) and an exact `level=` on `/v1/events`, so "slowest queries" and "only
     warnings" cover every stored event, not the newest 500.
  4. `before=` paging per kind in the tables (Load older).
