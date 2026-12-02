# CLAUDE.md — working on Glint

Glint is a local, language-agnostic debug and observability desk for developers and their AI agents:
any program sends events (values, logs, SQL, exceptions, LLM calls, agent steps) to a local daemon;
Glint shows them as a live feed and exposes them to agents over MCP.

Read before non-trivial work:
- `docs/ARCHITECTURE.md` — the shape of the system and why.
- `docs/PROTOCOL.md` — wire protocol v1 (normative).
- `docs/adr/` — decisions already made. Don't relitigate them; write a new ADR to supersede one.

## Status

M0 done: `glintd` ingests the native protocol, stores in SQLite + FTS5, streams over WebSocket and
serves the UI. The UI (`ui/index.html`, single file, no build step; design system in DESIGN.md, tokens enforced by `ui/check_tokens.py`, every component at `/gallery`) follows PRODUCT.md principle 0
"answer first": one status line (newest unseen failure, waiting pause, or All quiet), then the
section bar (Problems, Runs, Code, Agents; Settings and Docs open in the same frame, named at its
end) with a hash route per place (`#/project/<p>/<section>`, `#/settings`, `#/docs/<id>`).
Next: M1 in `docs/ROADMAP.md`.
An optional Classic layout (`ui.layout` = `classic` in `/v1/settings`; switch in ⋯, ⌘K, Settings)
draws the same window as a sidebar of entry types, a table per type and a page per entry
(`#/project/<p>/classic/<type>[/<id>]`; `cl*` functions and `cl-` classes in `ui/index.html`,
design in `docs/design/classic-view.md`). It counts and filters what it loaded on the client;
Answer first stays the default and draws as before.

M1 in progress: the `glint` CLI
(`send`, `pipe`) is done, as are SDKs for JS/TS, Python and PHP with the conformance suite
(`spec/conformance/`, runner `glint conformance`).

M2 in progress: MCP server (`/mcp`, `glint mcp`), control plane (pause/resume from UI, MCP, API),
`glint.pause()` in the JS SDK and the Claude Code hooks adapter
(`glint hook`, `docs/mappings/claude-code.md`) are done.

MCP tool list (`crates/glint-mcp/src/tools.rs`): 10 tools, each description starting "Call this …"
(when to call it), under 8.5 KB in all (a test checks); the pre-0.1.10 names still answer, unlisted.
`glint hook` speaks only when something failed: one line at SessionStart (silent with no failures in 24 h or glintd down), after each Bash command (PostToolUse:
what failed while it ran, file:line, the failing frame's values (`frames[].vars`, captured by the Python, PHP and Node SDKs; `glint-core::values`), the caller that passed the bad value from the code index (`glint-index::at`, `GET /v1/graph/failure`; callers too in `glint_last_error`), "call glint_last_error"), and the Stop guard; all of them only
count failures from the agent's own git checkout (`Checkouts` in `hook.rs`). `glint php-serve` runs
`php -S` with a wrapper router, because PHP skips auto_prepend_file for router scripts. Python's
global shim also watches `logging` (ERROR and up outside framework requests); a fetch/requests call
refused by this machine is a warning (`refused: true`), not a failure.

`glint install` / `uninstall` / `doctor` (`crates/glint-cli/src/install.rs`, agents in `agents.rs`): glintd as a login
service and a zero-config global `glint()` for PHP (auto_prepend_file), Python (.pth → builtins)
and Node (NODE_OPTIONS --import); the SDKs are embedded with `include_str!`, so SDK edits ship with
the next `glint` build. Test it with `HOME=<tmp>` plus `--php-ini-dir` / `--shell-profile`, never
against the real home. Safety rules: what install writes is recorded in `~/.glint/installed.json`
(uninstall and doctor read it); PHP's prepend is a PHP-5-safe stub next to `99-glint.ini` that
includes the SDK only if it exists; NODE_OPTIONS is set only for Node with `--import` and only
while global.mjs exists; uninstall sweeps every PHP's ini folder only when HOME is the account's
real home. glintd binds its port before opening the store, moves a corrupt DB aside, and waits for
a taken port under the login service (`GLINT_WAIT_FOR_PORT=1`).

Desktop app in `app/` (Tauri 2, its own Cargo workspace so `cargo test --workspace` never builds
it): tray state, notifications for new failures and pauses, ⌥⌘G, glintd autostart; window shows
glintd's UI. `app/bundle-macos.sh` makes `target/release/Glint.app` without tauri-cli; icons come
from `app/icons/make.py`. The CLI lives in `Contents/Resources/bin` because `glint` and `Glint`
collide on case-insensitive file systems.

Chrome extension in `extension/` (MV3, loaded unpacked, fixed ID from the manifest `key`; ADR 0009):
per-site switch in the popup; the browser script runs in the page's world at document_start
(`main.js` + `glint.js`, a copy of `sdks/browser/glint.js` a test keeps equal; ADR 0010), events go
page → `content.js` → service worker → glintd (guard: `extension_origins`, POST /v1/events only), a
declarativeNetRequest session rule per tab sets `traceparent` on the site's fetch/XHR calls. It also
sends console.log/info/debug and every request (per-site switch, on by default; 100 per 5 s cap). Users get it from `~/.glint/extension`, copied when
missing or older by `glint install`, `glint sync-sdk` (Glint.app at every start; the app also
copies `Contents/Resources/extension` itself when its quarantined CLI cannot run) and
`glint extension` (`crates/glint-cli/src/extension.rs`, files embedded like the SDKs); Settings →
Browser pages shows it (`GET /v1/extension`, `POST /v1/extension/reveal`).

Agent activity log (`glint-core::agents`): every MCP tool call and hook action is recorded in the
store next to events (same retention); `GET /v1/agents/stats`, `glint stats`, the Agents section (g)
and "read by" marks in a run. `examples/agent-eval/` is an opt-in A/B experiment (costs money,
never run by tests).

`scripts/clean-mac-check.sh` (CI: `.github/workflows/clean-mac.yml`) installs the DMG like a new
tester (quarantine flag on), runs setup through glintd and checks PHP, Python, Node, Claude Code,
agent detection, `glint report` and uninstall; locally it runs in a sandbox HOME on a spare port.
"Save diagnostics report" (`POST /v1/report`) and `glint report` share `glint-server::report`.

Framework integrations with no code, hooked in by the global shims: Laravel (`sdks/php/src/Laravel.php`,
via an `env()` defined before Laravel's), Symfony (`sdks/php/src/Symfony.php`: requests, Doctrine DBAL
SQL, Messenger messages, via `APP_RUNTIME` naming `Glint\SymfonyRuntime` when the app uses the default
runtime), Django, Flask, FastAPI, SQLAlchemy, requests, httpx, and Celery and RQ workers (a run per
task or job) (`sdks/python/glint/_frameworks.py`, via a `sys.meta_path` hook), Node servers, Express, Next.js,
fetch, pg, mysql2, node:sqlite, better-sqlite3 and Prisma (`sdks/js/src/frameworks.js`), plus a Vite plugin
(`sdks/js/src/vite.js`), and React Native/Expo through Metro (`withGlint()` in
`sdks/js/src/metro.cjs` appends `react-native-core.js` to InitializeCore in dev bundles only; it
reaches glintd at 127.0.0.1 or 10.0.2.2; phones on Wi-Fi only through the opt-in phones listener,
`glint-server::devices`, token per session, PROTOCOL §1.1). One run per request with a `core.measure` root; manifest in
`docs/mappings/frameworks.md`; `python3 examples/frameworks/check.py` checks them live.

Electron (`sdks/js/src/electron.js`, loaded by global.mjs when `process.versions.electron` is set;
dev only, Electron honours NODE_OPTIONS unpackaged): main-process rejections and crashed helpers, a
session preload (`electron-preload.cjs`) that runs the browser script in every renderer of the
app's own pages with events sent over IPC to main, a run per process (`origin.thread` main,
renderer, utility). `glint run` (`crates/glint-cli/src/run.rs`) runs a program in its own process
group, hidden for Electron (`GLINT_ELECTRON_HIDDEN`, temp userData), stops its tree at the time
limit and sums up its failures by pid; `check.py electron electron-vite` checks both live.
`glint run` and `glint env` need no install: `run::kit` unpacks the SDKs embedded in `glint` into
`~/Library/Caches/glint/sdk-<version>-<hash>` and `run::program_env` sets NODE_OPTIONS, PYTHONPATH,
PHP_INI_SCAN_DIR for that command only. Origins skip forwarding wrappers (`pickFrame` in
sdks/js/src/index.js: the frame's source line forwards its args, or `GLINT_ORIGIN_SKIP`) and keep
callers in `origin.stack`.

Test runs and handled errors with no project edits (`docs/capture.md`): pytest, unittest
(`sdks/python/glint/_tests.py`), jest, vitest, mocha, `node --test`, Playwright Test (`sdks/js/src/tests.js`; Cypress opt-in through `cypressEvents`) and
PHPUnit 10+ (`sdks/php/src/PHPUnit.php`) send each failing test as `core.exception` labelled
`test failed` with `payload.test`, and one root `core.measure` summary that names the run (run kind
`test`); runners share their run through `GLINT_RUN`. `glint run` also groups a test command's run and
reads JUnit XML, then FAIL lines, `glint junit`, `glint tail <log>` (`crates/glint-cli/src/{testrun,tail,stack}.rs`). Errors
a program catches and logs carry `meta.handled` (Python logging, Node console.error/pino/winston/
electron-log, `Glint\MonologHandler`).

Replay and tests from a run (`crates/glint-mcp/src/{replay,testgen}.rs`, PROTOCOL §7.3): request
roots carry `payload.request` (headers, body up to 64 KB) from the SDKs and OTLP server spans;
`GET/POST /v1/replay` (curl, resend to loopback only, redacted values as named placeholders the
caller fills, `confirm` for non-GET, new run `replay-<ulid>` via `X-Glint-Run` and
`X-Glint-Replay-Of`), `GET /v1/testgen` (pytest, jest, vitest, phpunit, laravel; text only, never
written into the project), MCP `glint_runs action=curl|replay` and `glint_last_error action=test`,
window buttons on a request's root and on exceptions.

`glint expect` / MCP `glint_wait_for expect=[…]` / `POST /v1/expect` share `glint-core::expect` (term syntax, evaluator, async runner).

Grouping model (`glint-core::grouping`): a project is a git repository; `GET /v1/projects` is a
catalog derived on read from every run (kind repo, named, elsewhere, system or agent; a web
server's subfolder project such as `wp-admin` folds into its site when one process served both),
with pin and hide in `project_prefs`. A failure is error level, not bookkeeping and not from an
agent (`origin.lang = "agent"`); failures group by signature (`events.sig`, filled by the schema v1
migration for old rows) into problems (`/v1/problems`, MCP `glint_problems`, the Problems view).
Runs carry a kind (request, job, script, browser, agent); agent sessions are listed only in Agents
(`/v1/agents/sessions`). System tools' own crashes are dropped unless `system_crashes` is on.
Inline code run inside a repository (`<stdin>`, `<string>`, `[eval]`, `Command line code`) goes to
the project `inline code` (Elsewhere; `grouping::INLINE_PROJECT`, schema v2 moves stored rows), and
Elsewhere failures stay out of the UI's status line unless that folder is the one shown.

Fragile code map (`crates/glint-index`, ADR 0006, `docs/design/fragile-map.md`): ranks a project's
files by runtime failures (where they broke, stacks, recency), slow queries, git churn, fan-in and
test mentions. Lexical index (regex per language family, no tree-sitter) of the git checkout an
event points into, cached in memory by checkout and HEAD, built on blocking threads. Served as
`GET /v1/fragile`, MCP `glint_fragile`, `glint fragile`, the Code section (`f`, with a Code map
tab: every file as a tree, levels in `glint-index::map`, `GET /v1/codemap`, MCP `glint_fragile tree=true`), and one quiet line
in `glint hook` when an agent opens or edits a file that failed in the last 7 days (`GET /v1/failures/file`, once per file per session). `/v1/source` and `/v1/open` also take
`project` + `file` for indexed files only. Since ADR 0007 the index is a tree-sitter call and import
graph (`parse.rs` 18 grammars via `tags.scm`, `graph.rs` name resolution, `nav.rs` callers/callees
for `GET /v1/graph` and MCP `glint_callers`); requests start a background refresh that re-parses
only changed files (mtime/size), and glintd saves each checkout's index in `~/.glint/index/`.
Fixture: `crates/glint-index/tests/fixtures/polyglot`.

OTLP receiver (`crates/glint-ingest/src/otlp/`, `crates/glint-server/src/otlp.rs`) on glintd's own
port and `:4318`: programs in Go, Java, .NET, Ruby and Rust report through OpenTelemetry with no
Glint code (a trace is a run, root span its `core.measure`, stacks parsed in `otlp/stack.rs`); OTLP
needs no `X-Glint` from a loopback program without Origin or Sec-Fetch headers (PROTOCOL §1);
`python3 examples/otel/check.py` checks Go, Python and Java live.

Run diff and findings (`docs/run-diff.md`): `glint-core::diff` compares a failed run with the
last passing run of the same thing (`identity` per run kind, `find_base`), `GET /v1/runs/diff`,
MCP `glint_runs diff=`, one line in `glint_last_error` and in the PostToolUse report, "Compare with
last good run" in the run head and "Compare" on problems. `glint-core::findings` (N+1, slow SQL,
slower runs, flaky with no code change) from stored events only, `GET /v1/findings`, MCP
`glint_problems kind=findings`, a folded group at the end of Problems, never in the status line.

M3 in progress: OTLP receiver mapping GenAI spans to `llm.call`
(`docs/mappings/otlp.md`), LLM card in the UI, MCP `glint_llm`. Eval datasets
(`glint-core::evals`, table `eval_cases`, `/v1/evals`, MCP `glint_llm action=candidates|add|datasets|export`, `glint eval`): recorded
calls saved as cases, exported as JSONL, replayed by `glint eval replay` (the only place Glint calls
a model; user's key, asks first, never run by tests).

Crates that exist: `glint-protocol`, `glint-core`, `glint-store-sqlite`, `glint-ingest` (native, otlp, agent hooks),
`glint-server`, `glintd`, `glint-cli` (binary `glint`), `glint-mcp`, `glint-index`, `glint-env` (project markers, test runners, editors, php-fpm, programs started before setup); SDKs in `sdks/{js,python,php}`. The rest of the layout in ARCHITECTURE §10 is planned, not present.

## Stack

- Rust (stable, edition 2024) workspace in `crates/`. Async: `tokio`. HTTP/WS: `axum`. Store:
  `rusqlite` (bundled, FTS5) behind the `Store` trait. MCP: hand-written in `glint-mcp`
  (ADR 0004). Errors: `thiserror` in libraries,
  `anyhow` only in binaries. Logging: `tracing`.
- Desktop shell: Tauri 2 in `app/`, embedding `glint-server`.
- UI: one file, `ui/index.html` (plain JavaScript, no build step), compiled into glintd with
  `include_str!` and shown by the Tauri window and any browser alike.
- SDKs in `sdks/<lang>/` use each ecosystem's native tooling and zero or near-zero dependencies.

## Invariants — do not break

1. **The protocol is the product.** `spec/` (JSON Schemas) is the source of truth. Change a kind's
   schema first, then Rust types, renderer, SDKs. Kinds change additively; a breaking change is a
   new kind name.
2. **The core knows no language or framework.** Nothing in `glint-core` / `glint-protocol` may
   mention PHP, Laravel, Django, etc. Language knowledge lives in `glint-ingest` adapters, `glint-env`
   (detection on this machine), `sdks/` and `integrations/`.
3. **Unknown is fine.** Unknown kinds and unknown `meta` keys are stored and rendered generically,
   never rejected.
4. **Dependency direction:** `glint-protocol ← glint-core ← {store-sqlite, env ← ingest, index ← mcp, ai} ←
   glint-server ← {glintd, app, glint-cli}`. `glint-core` must not depend on axum, Tauri, SQLite or
   any LLM client.
5. **Read-your-writes.** `POST /v1/events` answers only after the events are stored; the writer
   still batches concurrent requests into one transaction. Events are stored before they are
   published on the bus.
6. **SDKs never hurt the host program**: no throws, no blocking network calls (except `pause`),
   bounded queues, disabled in production by default.
7. **Local-first and private.** Loopback by default. Nothing goes to a remote model unless the user
   enables `glint-ai`, and redaction runs first.
8. **MCP output is token-budgeted.** Tools return compact projections first; full payloads on request.

## Adding things

- **New kind:** `spec/kinds/<kind>.schema.json` → type in `glint-protocol` → renderer in
  `ui/index.html` → MCP projection in `glint-mcp` → conformance fixture → docs table in
  `PROTOCOL.md`.
- **New ingest adapter:** module in `crates/glint-ingest/src/<name>/`, translates foreign bytes to
  `Envelope` only, mapping table in `docs/mappings/<name>.md`, golden tests with recorded input.
- **New language SDK:** `sdks/<lang>/` with a `conformance.<ext>` program; must pass
  `glint conformance -- <runtime> sdks/<lang>/conformance.<ext>` (20/20) and be added to
  `crates/glint-cli/tests/sdks.rs`. `sdks/js` is the reference implementation. Update
  `spec/support-matrix.yaml`.
- **New framework integration:** `integrations/<framework>/`, builds on the language SDK, emits only
  existing kinds or `x-<framework>.*` kinds, ships a manifest of the kinds it emits.

## Commands

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p glintd                      # http://127.0.0.1:23600, DB at ~/.glint/glint.db
GLINT_DB=/tmp/g.db GLINT_ADDR=127.0.0.1:23700 cargo run -p glintd
curl -d '{"kind":"core.value","payload":{"value":42}}' http://127.0.0.1:23600/v1/events
cargo run -q -p glint-cli -- send 42 '{"a":1}' hello --label demo
npm run dev 2>&1 | cargo run -q -p glint-cli -- pipe --label web
```

`glint pipe` must never break the user's pipeline: output is echoed byte for byte, and when
glintd is down lines are dropped with one warning. `glint send` fails loudly instead.

`ui/index.html` is compiled into the binary (`include_str!`): rebuild `glintd` after editing it.

Low disk? `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` keeps `target/` under 1 GB.

## Conventions

- Tests next to code; golden/fixture tests for adapters; conformance tests for SDKs.
- Benchmarks for ingest and store paths in `benches/`; keep within budgets in ARCHITECTURE §12.
- Commit messages: imperative, explain why. One concern per commit.
- Docs are part of the change: protocol, kind or adapter changes update `docs/` in the same commit.
