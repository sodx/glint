# Smart defaults: Glint decides what the window used to ask

Tesler's law: the complexity of choosing an editor, a test runner or a time window does not go
away when we put a select in front of it; it moves to the user, who pays for it every time and
often answers wrong. Glint already holds most of the evidence needed to answer for them. This
note lists every choice the window asks for, what Glint knows that can decide it, how sure that
is, how other tools solve the same problem, and the architecture that came out of it.

Product boundaries hold throughout: everything is read on this machine, nothing leaves it, Glint
never writes to the user's project, and the MCP server keeps its 10 tools.

## 1. Inventory: every choice the window asks for

| # | Where | Control | Who chooses today | Default today |
| --- | --- | --- | --- | --- |
| 1 | Settings, Editor | **Open files in** select (`editor` in config.toml, `GLINT_EDITOR`) | the user, once, if they find it | "First installed": the first app of a fixed list (VS Code, Cursor, PhpStorm, Zed, Windsurf, WebStorm, PyCharm, IDEA, Sublime) that has a bundle in `/Applications` |
| 2 | A failed run or failure, next to **Copy as test** | runner select: Project's runner, pytest, Jest, Vitest, PHPUnit (Laravel), PHPUnit | the user, per browser (`localStorage.testRunner`), the same for every project | "Project's runner": `artisan` → Laravel, else PHP → PHPUnit; `"vitest"` anywhere in package.json → Vitest, else JS → Jest; anything else → pytest |
| 3a | Agents view | **Show** Last 24 hours / 7 days / 30 days | the user, every visit | 7 days |
| 3b | Agents view | **in** every project / a project | the user | the project you are in |
| 3c | Agents view | **Read in time within** 5 / 10 / 30 / 60 min | the user | 10 min |
| 4a | Docs and first-run "Try it" | language tabs PHP / Python / Node / Browser / HTTP | the user, once (`localStorage.lang`, shared by every tab box) | PHP (first-run) or the first tab (docs) |
| 4b | Search bar | **Search in** This run / This project / Every project | the user, per search | This run |
| 4c | Settings, Stored events | keep days, max events, max DB size; switches for system crashes, agent context, stop guard, redaction; secret lists; addresses | the user | sensible numbers; these are policies, not facts Glint can detect |
| 4d | Phones listener | port (CLI `glint devices on --port`, no window control) | the user, rarely | 23601 |
| 4e | First-run (This Mac card) | one button that installs everything; no choice | none | n/a |
| 4f | Command palette | "Open files in …" entries, one per editor | the user | same as #1 |

4c are real preferences (how much disk to spend, whether an agent may be sent back): no signal on
the machine says what the user wants, so they stay settings. 4b is a scope the user changes per
question, not a default. 4d and 4e ask nothing in the window. The work is #1, #2, #3 and #4a.

## 2. Each choice: how often it is wrong, and what can decide it

### 2.1 Editor (#1)

**How often wrong or unset.** The setting is empty on a fresh install, so the fixed list decides.
On this Mac both VS Code and Cursor are installed; the list says VS Code because it comes first,
not because it is used. Anyone with a JetBrains IDE and VS Code (common for PHP: PhpStorm plus
VS Code for everything else) gets VS Code for a Laravel project. Anyone who moved to Cursor but
kept VS Code installed gets VS Code. The list is right only when exactly one editor is installed.

**Signals Glint has or can get cheaply and locally**, strongest first:

| Signal | How | Cost | Confidence | Notes |
| --- | --- | --- | --- | --- |
| The user's explicit choice | `editor` setting / `GLINT_EDITOR` | none | certain | already stored |
| The app the coding agent ran in, for this project | Claude Code's hook runs `glint hook` inside the agent's process, so it sees the agent's environment: `__CFBundleIdentifier` (macOS sets it to the app that started the terminal: `com.microsoft.VSCode`, `com.todesktop.230313mzl4w4u92` = Cursor, `dev.zed.Zed`, `com.jetbrains.PhpStorm`), `TERM_PROGRAM` (`vscode` for VS Code, Cursor and Windsurf; `zed`), `TERMINAL_EMULATOR=JetBrains-JediTerm` | three env reads per session start | high when it names an editor; ignored when it names a terminal (Terminal, iTerm2, Ghostty, Warp) or the Claude desktop app | the person working on this project is literally inside that editor |
| The editor that has this folder open or recently opened | VS Code family keeps one `workspaceStorage/<hash>/workspace.json` per opened folder (`{"folder": "file:///Users/me/shop"}`), the folder's mtime is when it was last used; JetBrains keeps `options/recentProjects.xml` with each project path | a directory listing and small JSON reads under `~/Library/Application Support/{Code,Cursor,Windsurf}/User/workspaceStorage`, `JetBrains/<Product><version>/options` (Linux: `~/.config/...`) | high: per project, per editor | read only; nothing copied or stored |
| Project markers | `.cursor/` or `.cursorrules` → Cursor; `.idea/` → a JetBrains IDE (PhpStorm for composer.json, PyCharm for Python, WebStorm for package.json, else IDEA); `.zed/` → Zed; `.vscode/` → VS Code (or Cursor when only Cursor is installed) | a few `stat` calls at the checkout root | medium: teams commit `.vscode/` and `.idea/` for others | only counted when that editor is installed |
| Editors running now | `ps -axo comm=`: paths under `/Applications/<App>.app/Contents/MacOS/` | one process listing, cached a minute | medium: the one open now is likely the one in use; ambiguous when several run | |
| Editor used most recently | mtime of each editor's own state file: `Code/User/globalStorage/state.vscdb`, the same for Cursor and Windsurf, `Zed/db`, `Sublime Text/Local/Session.sublime_session`, `JetBrains/<Product>*/options` | a handful of `stat` calls | medium | on this Mac: VS Code yesterday, Cursor in August |
| `$VISUAL` / `$EDITOR` of glintd | `code`, `cursor`, `zed`, `subl`, `idea`, `pstorm`, `pycharm`, `webstorm`, `windsurf` (with `--wait` stripped) | none | low: glintd usually runs from launchd without the shell's variables; and `$EDITOR` is often vim | still worth reading for Linux and `glintd` started by hand |
| Installed apps | bundles in `/Applications`, `~/Applications`; commands on `PATH` elsewhere | already done | low | today's only signal |

The open endpoint itself is not evidence: it opens whatever Glint decided, so "the editor that
last opened a file" would only repeat the decision. Spotlight's `kMDItemLastUsedDate` would be a
good recency signal but is `(null)` on machines with indexing off (this one), so state-file
mtimes stand in for it.

**Conflicts.** Two editors with the project open (VS Code and Cursor share the format): the more
recently used folder wins. An agent in VS Code's terminal while `.idea/` is committed: the agent
wins, it is the person, not the repository. A marker for an editor that is not installed is
dropped. Several editors running: the most recently used of them.

**How other tools do it.**
- *GitHub Desktop* detects installed editors per platform from a fixed table of bundle ids
  (macOS: Launch Services lookup by bundle identifier; Windows: registry uninstall keys; Linux:
  known paths), then asks once with the first found preselected. It never guesses per project.
- *JetBrains Toolbox* knows exactly which IDEs and versions are installed because it installed
  them, and opens a project in the IDE that last opened it (its own recent-projects list), the
  per-project, recency-based rule we copy.
- *VS Code's "Open With"* and macOS Launch Services: per file type, the default handler, with a
  remembered "always use" override. The pattern is a decided default plus a quiet override.
- *Raycast* ranks apps and commands by frecency (frequency and recency of use) rather than asking.
- *Sentry / Rollbar / Ray / Spatie Ignition*: Ignition reads an `editor` config with a default
  per framework (PhpStorm for Laravel is common); Ray asks in preferences. These are the "select
  in settings" pattern we are moving away from.
- *Claude Code's own `/ide`* detects the IDE from `TERM_PROGRAM` and the parent process when
  running inside an IDE terminal: the agent-environment signal we use.

### 2.2 Test runner for Copy as test (#2)

**How often wrong or unset.** The select's value is per browser and global: choose Vitest once
for a frontend project and every pytest project now gets Vitest tests until you notice.
"Project's runner" is a three-line guess: a Node project with `node --test` or Mocha gets Jest; a
Python project is always pytest (fine), a Laravel app is right, a plain PHP app is right. The
package.json check matches `"vitest"` anywhere, including a project that only mentions it in a
script name.

**Signals**, strongest first:

| Signal | Source | Confidence | Notes |
| --- | --- | --- | --- |
| The user's explicit choice for this project | stored per project (see 4) | certain | replaces the per-browser value |
| The runner Glint saw run this project's tests | `payload.test.runner` of recorded test failures and summaries (Glint's runner hooks for pytest, unittest, Jest, Vitest, Mocha, node:test, PHPUnit; `glint run`'s output parsing) | high | the runner that actually ran here, the newest wins |
| Test commands that passed in this project | `test_runs.command` from Claude Code's hook (`npx vitest run`, `php artisan test`, `npm test`) | high | `npm test` is resolved through `scripts.test` |
| Project files | `artisan` → Laravel; `composer.json` require-dev `phpunit/phpunit` or `pestphp/pest`, `phpunit.xml(.dist)` → PHPUnit; package.json `scripts.test` (`vitest`, `jest`, `node --test`, `mocha`), `devDependencies`/`dependencies` keys, top-level `"jest"`, `vitest.config.*`, `jest.config.*`, `.mocharc.*`; `pytest.ini`, `conftest.py`, `[tool.pytest.ini_options]` in pyproject.toml, `[pytest]` in tox.ini, `[tool:pytest]` in setup.cfg, `pytest` in requirements files | high for one runner, medium when two compete | lockfiles name the package manager, not the runner, and add nothing package.json lacks |
| Language of the project's events | `origin.lang` of recent events: Python → pytest, PHP → PHPUnit, JS → Jest | low | a project with no files on this machine (a container) |
| Global default | pytest | low | |

A project can have several runners (a Laravel app with Vitest for its frontend). A request test
should match the language of the server that answered, a unit test must match the language of
the failing function. So detection returns the runners in order and the test writer takes the
first that fits the failure's language, else that language's own default.

**Conflicts.** Jest and Vitest both in devDependencies: `scripts.test` decides, then a config
file, then the newer runner (Vitest) with medium confidence and the other listed. A recorded
runner beats project files (the files may describe an abandoned setup). Mocha and node:test were
not writable at all; they now are (`node:test` with `node:assert/strict`, Mocha with `it` and
`node:assert`), so a Node project gets a test it can run.

**How other tools do it.** VS Code's Test Explorer adapters (Jest, Vitest, Python) detect by
config files and dependencies and fall back to asking; the Python extension asks once
("Configure Python Tests") and writes the answer into `.vscode/settings.json`. JetBrains creates
run configurations from the framework it finds in dependencies (pytest in the interpreter, Jest
in package.json) and lets you change the default test runner per project in settings. Neither
uses "which runner actually ran here"; Glint can, because it records runs.

### 2.3 Agents view (#3)

**Time window.** 7 days is right for an active project and empty for one used once 20 days ago,
and too coarse when an agent worked all morning. Signal: the agent sessions Glint keeps (one
query, already indexed). Rule: the shortest of 24 hours, 7 days, 30 days that holds at least 3
sessions, else the shortest that holds any, else 7 days. **Project**: the project you are in, or
every project when no agent worked in it within 30 days (the view would otherwise open empty and
ask you to widen it). **Read in time within**: a judgment about what "in time" means, not a fact;
it stays 10 minutes, shown as a value with an override.

### 2.4 Language tabs in the docs and first-run (#4a)

The tab defaults to PHP for everyone. Signal: `origin.lang` of the project's recent events (or of
every project on the first-run card); Node, TypeScript and JS map to Node, `browser` to Browser.
The user's own click still wins and is remembered as today.

## 3. Architecture

### 3.1 One module

`crates/glint-core/src/detect.rs` holds every rule. It is split into

- **pure deciders** that take evidence and return a [`Decided`] value: `runners(root, evidence,
  langs, choice)`, `editor(root, choice, hosts, env)`, `agents_window(session ages)`,
  `language(langs)`; unit-tested over fixture projects in `crates/glint-core/tests/fixtures/`;
- **probes** that gather evidence: `probe_env(home)` reads installed bundles, the process list,
  editor state mtimes and workspace records (cached for 60 s; a probe costs a few ms);
  `RunnerEvidence::gather(hub, project)` and `hosts(hub, project)` read the store.

`glint-core` already reads files (config.toml) and owns the `Hub`, so both glint-server and
glint-mcp reach it without a new crate.

**Caching and invalidation.** Project files are read on every decision: a dozen `stat` calls and at
most four small reads (package.json, composer.json, pyproject.toml, setup.cfg), each capped at
256 KB, well under a millisecond, so a change on disk shows at once and no invalidation is
needed. Store evidence is a few indexed queries. The machine probe (process list, editor state)
is the only thing cached, for 60 seconds. New evidence (a test run, an agent session) shows on
the next request because nothing about the project is cached.

### 3.2 Precedence

`explicit user choice > recorded evidence > project files > environment > global default`, with
the events' language between project files and the global default for the runner. Every decided
value says which tier decided it:

```json
{ "value": "vitest", "source": "recorded", "confidence": "high",
  "why": "Vitest ran this project's tests (newest of 4 test runs)", "also": ["jest"] }
```

`source` is one of `choice`, `recorded`, `project`, `language`, `environment`, `default`.

### 3.3 API

`GET /v1/project/defaults?project=shop` →

```json
{ "project": "shop", "root": "/Users/me/shop",
  "editor": { "value": "cursor", "source": "project", "confidence": "high", "why": "Cursor has this folder open (2 hours ago)" },
  "runner": { … }, "runners": [ { … }, … ],
  "agents": { "days": { … }, "project": { … }, "within_min": { … } },
  "language": { … } | null }
```

Without `project` it decides for the machine (editor, language over every project). The window
asks once per project switch.

### 3.4 Explicit choices and going back to automatic

- **Editor**: the existing `editor` setting is the override; empty means automatic. The window
  shows "Opens in VS Code · used most recently" with a **Change** link; the select it reveals
  starts with "Automatic (VS Code)", which clears the setting. `GLINT_EDITOR` still wins.
- **Runner**: per project, in the project preferences Glint already keeps in its database (next to
  pinned and hidden): `POST /v1/projects/{name}` with `{"runner": "vitest"}`, `{"runner": ""}` for
  automatic. MCP and the window read the same value. The per-browser `localStorage.testRunner`
  is gone. The window shows "Copy as test" with the decided runner as quiet text that opens the
  override; its first entry reads "Vitest (detected)".
- **Agents window**: the three values are a sentence ("Last 7 days in shop · read in time within
  10 min") with **Change**; a changed value is remembered in this browser and the bar offers
  **Automatic** to drop it.
- **Language tab**: the click is the explicit choice, as today.

No new settings. The global per-browser runner value is removed because detection plus the
per-project override make it pointless.

### 3.5 MCP and CLI

- `glint_last_error action=test` without `runner=` uses the per-project choice, else the detected
  runner for the failure's language, and its answer says where the runner came from. The tool
  count and description budget do not change (the description gains no words: the runner list is
  replaced by "runner= to override").
- `POST /v1/open` without `editor=` decides per event: the event's project and checkout give the
  agent host, workspace records and markers.
- `glint hook` adds the three environment values (`__CFBundleIdentifier`, `TERM_PROGRAM`,
  `TERMINAL_EMULATOR`) to the SessionStart it forwards; the session event keeps them as
  `payload.host`. No other variable is read, and the values are app ids, not paths or secrets.

### 3.6 How the window shows a decided value

A decided value is text, not a form field: what was decided, then why in a few quiet words, then
one quiet **Change**. The select appears only after Change. This follows the measured cost of
choice (Hick: every visible option costs reading time) and Nielsen's visibility of status: the
user sees what Glint will do and can correct it in one click.

## 4. Privacy

Every signal is read on this machine by glintd or the `glint` CLI, read only. The editor probe
reads paths of folders the user opened in their editors and keeps none of them; it compares them
with the project's checkout and drops the rest. Agent host values are three app identifiers.
Nothing is sent anywhere, and nothing is written to the user's project.

## 5. Left out, and why

- **Monorepos** with the runner in a subfolder (`web/package.json`): detection reads the checkout
  root only; recorded runs still name the runner once tests ran under Glint.
- **Zed's recent projects** live in an SQLite database; reading it needs a schema we do not own.
  Zed is found by its marker, its running process and its state mtime.
- **unittest-only Python projects** get pytest tests, which pytest runs and which a unittest
  project can run with `pytest` installed; writing `unittest.TestCase` tests is a separate change.
- **Phones listener port**: no window control asks for it; a busy port is reported, not chosen.
- **Search scope** stays a per-search choice.
