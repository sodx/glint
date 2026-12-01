# Glint wire protocol: v1

Status: draft, normative. The machine-readable source of truth is `spec/envelope.schema.json` and
`spec/kinds/*.schema.json`. If this document and the schemas disagree, the schemas win and this
document has a bug.

The key words MUST, SHOULD and MAY are used as defined in RFC 2119.

---

## 1. Transport

- Base URL: `http://127.0.0.1:23600` (override with `GLINT_URL`).
- All bodies are UTF-8 JSON, sent as `Content-Type: application/json` or `application/x-ndjson`.
- No auth on loopback. When the server binds beyond loopback, it requires
  `Authorization: Bearer <token>` (token from `GLINT_TOKEN`).
- Requests with an `Origin` header that is not on the server allowlist are rejected with `403`.
  Pages of local dev servers (`localhost`, `127.0.0.1`, `*.localhost`, `*.test`, and the names in
  the `browser_origins` setting, such as `*.ddev.site`) may send events and wait for their own
  pause, and nothing else. A refused `POST /v1/events` names that setting in its `403` body, and
  the browser script says it once in the console.
- Browser extensions named in the `extension_origins` setting (`chrome-extension://<id>`; the
  default is Glint's own, ADR 0009) may send events (`POST /v1/events` and its preflight) and
  nothing else. Another extension's refused `POST /v1/events` names that setting.
- Everything except sending events (`POST /v1/events`, and OTLP as below), waiting for one's own pause
  (`GET /v1/ctl/<id>`), the browser script, the window's page and `/mcp` needs the header
  `X-Glint: 1` (or the window's own `Origin`). A web page cannot add that header to a request to
  another origin, so it cannot read events or start anything (setup, editors) behind the user's
  back. A request a browser marks as made by another site (`Sec-Fetch-Site: cross-site` or
  `same-site`) is refused even with the header. From a terminal:

  ```bash
  curl -H 'X-Glint: 1' 'http://127.0.0.1:23600/v1/events?level=error&limit=5'
  ```

- OpenTelemetry exporters post OTLP (`POST /v1/traces`, `/v1/logs`, `/v1/metrics`) to the same
  port, and they cannot add `X-Glint` unless someone sets `OTEL_EXPORTER_OTLP_HEADERS`. So OTLP is
  taken without the header when all of these hold, and otherwise needs it like any other request:
  - the peer is a loopback address (a listener bound beyond loopback asks other machines for the
    header; the containers listener and the phones listener take `/v1/events` only);
  - there is no `Origin` header and no `Sec-Fetch-*` header;
  - the content type is `application/x-protobuf`, `application/protobuf` or `application/json`.

  Why this is safe: a browser always sends `Origin` with a POST and `Sec-Fetch-*` with every
  request, `<form>` posts and `no-cors` fetches included, and a page cannot send a protobuf or JSON
  content type to another origin without a CORS preflight, which glintd refuses. What is left is
  a program on this machine, which could already post `/v1/events`. OTLP only adds events: nothing
  can be read through these paths. A page of a local dev server may post `/v1/events` but not OTLP.

- An Android emulator reaches this machine's loopback as `10.0.2.2` (Genymotion: `10.0.3.2`), so
  those two IP literals are accepted as `Host` on the main listener. They are not origins, and a
  page cannot use an IP literal for DNS rebinding.

### 1.1 Phones listener (opt-in)

Apps on a physical device on the same Wi-Fi (React Native, docs/capture.md) cannot reach
loopback. For them glintd can run a second listener, off by default:

- It starts only when a program on this machine asks, `POST /v1/devices {"enabled": true, "port":
  23601}` with `X-Glint: 1` (also `glint devices on` and Settings in the window), never from a
  config file, and stops with `{"enabled": false}`, `glint devices off`, the window's Turn off, or
  when glintd stops.
- It listens on `0.0.0.0:<port>` and accepts any IP literal or `*.local` name with that port as
  `Host`, since a phone names this machine by its LAN address.
- Every start makes a new 128-bit token. Each request must carry `X-Glint: 1` and
  `X-Glint-Token: <token>`, or gets `401`; anything but `POST /v1/events` gets `403`. Turning it
  off ends the token.
- `GET /v1/devices` (with `X-Glint: 1`, so programs on this machine only) answers `{enabled, port,
  address, since, token, accepted}`; `/v1/info` has the same without the token under `devices`,
  which the window and `glint doctor` show while it is on.

The trade-off: while it is on, anyone on the network who has the token can add events, and
coding agents read those events. Metro hands the token to the apps it serves
(`GET /glint/devices` on Metro, from `withGlint()`), and Metro answers anyone who can reach it, so
treat the token as known to that network while the listener is on. Nobody can read events,
settings or files through it. Simulators, emulators and USB Android phones (`adb reverse`) never
need it.

Events taken by this listener or by the one for containers (`remote_addr`) get
`meta.glint_via: "remote"`, set by glintd over whatever the sender wrote. For them `/v1/source`
and `/v1/open` show a file only when it lies in a git checkout on this machine (symlinks resolved,
not its `.git`, not a checkout at the home folder), so an event cannot name `~/.ssh/...` and have
the window or an agent read it.

## 2. Sending events

```
POST /v1/events
Content-Type: application/json

[ <envelope>, <envelope>, ... ]
```

- A single envelope object (not wrapped in an array) MUST also be accepted.
- With `application/x-ndjson`, send one envelope per line. The server MAY process lines as they stream.
- Response: `202 Accepted` with `{"accepted": n, "ids": [...], "rejected": [{"index": i, "error": "..."}]}`,
  sent after the accepted envelopes are stored, so a read issued afterwards sees them. `ids` lists the final
  ids of accepted envelopes in body order. A batch is never rejected as a whole because one envelope is
  invalid.
- A repeated `id` is treated as a client retry. The first stored copy wins, and later ones are ignored.
- Loopback servers only answer requests whose `Host` is `127.0.0.1:<port>`, `localhost:<port>` or
  `[::1]:<port>` (DNS-rebinding guard).
- Max body: 16 MiB. Max envelope: 1 MiB. A larger envelope gets `413`; use blobs (§6) instead.
  Events from other adapters (OTLP, agent hooks) larger than 1 MiB are stored with their longest
  strings cut (`…[truncated N bytes]`) and `meta.truncated` set to the original size in bytes.
- `429 Too Many Requests` with `Retry-After` means the writer queue is full. Clients drop those
  events quietly (counting them in `meta.dropped`) and do not retry.

## 3. Envelope

Only `kind` and `payload` are required. The server fills in everything else when it is absent.

| Field | Type | Req | Default / meaning |
|-------|------|-----|-------------------|
| `v` | int | no | `1` |
| `id` | string (ULID) | no | server-assigned. Clients SHOULD set it if they need to refer to the event later (`parent`, `ctl`). |
| `ts` | RFC 3339 string, µs precision | no | server receive time |
| `run` | string | no | server derives it from `origin.pid` and process start. SDKs SHOULD set one per request, test or CLI run. |
| `parent` | string (event id) | no | `null` |
| `parent` | string | no | the id of the event this one happened inside. SDKs set it to the enclosing `glint.measure()`, and OTLP sets it to the parent span. The UI nests by it. |
| `project` | string | no | the git repository of `origin.file`, else of `origin.cwd`. Linked worktrees name their main repository and add `origin.worktree` and `origin.branch`. Inline code run inside a repository goes to `"inline code"` (see below). Otherwise the cwd's folder name, else `"default"`. |
| `origin` | object | no | see §3.1 |
| `kind` | string | yes | namespaced kind, §4 |
| `payload` | any JSON | yes | kind-specific |
| `meta` | object | no | see §3.2 |

### 3.1 `origin`

`lang`, `runtime`, `framework`, `sdk` (`"<name>/<semver>"`), `file`, `line`, `col`, `fn`, `host`,
`pid`, `thread`, `cwd`. All are optional strings or ints. `file` SHOULD be absolute or relative to `cwd`.

`path_map` is for code that runs in a container or on another machine, where file paths are not
the paths on the machine running the server: comma-separated `<container path>:<host path>` pairs
(`/var/www/html:/Users/me/shop`), split at the first colon, so a host path may be a Windows path.
SDKs send the `GLINT_PATH_MAP` environment variable here. The server rewrites `origin.file`,
`origin.cwd` and each `payload.frames[].file` that starts with a container path (the longest
match wins), then drops `path_map`; the project is then derived from the host paths.

The server derives the project from `origin`: the git repository of the calling file's folder,
else of `cwd` (every linked worktree names its repository), else the name of `cwd`. Inline code run
inside a repository (`origin.file` is `<stdin>`, `<string>`, `[eval]`, `[stdin]`, `Command line code`
and the like: a heredoc piped into an interpreter, `python -c`, `node -e`, `php -r`) is not that
repository's program: its project is `inline code`, a folder elsewhere, unless the client named one.
Stored events are moved there by the schema v2 migration. System code is
never where a project is (`/usr`, `/System`, `/Library`, Homebrew, interpreter installations like
`~/.pyenv/versions` or `Python.framework`, `node:internal`): an exception reported with no call
site is located at its first frame outside system code and Glint's own SDK. An exception whose
every frame is system code is a system tool's own crash: the server marks it `origin.system = true`
and does not store it unless the `system_crashes` setting is on (the request still answers 202).

### 3.2 `meta`

| Field | Type | Meaning |
|-------|------|---------|
| `level` | `trace\|debug\|info\|warn\|error\|fatal` | default `debug` (`error` for `core.exception`) |
| `color` | `gray\|green\|orange\|red\|blue\|purple` | display hint |
| `label` | string | short caption shown next to the event |
| `screen` | string | named sub-feed. Switching screen clears the view, not the store. |
| `tags` | string[] | free-form |
| `size` | `sm\|md\|lg` | display hint |
| `hidden` | bool | stored, collapsed by default |
| `handled` | bool | the program caught this error and logged it (not a crash); still a failure |
| `redacted` | int | set by the server: how many secret values it replaced in this event before storing it. Clients do not send it. |

Unknown `meta` keys MUST be preserved and ignored.

## 4. Kinds

Kind names match `^(core|sql|http|llm|agent|ctl|x-[a-z0-9-]+)\.[a-z0-9_.]+$`.
Unknown kinds MUST be accepted and stored. Each kind's payload schema lives in
`spec/kinds/<kind>.schema.json`. Summary of v1 core kinds:

| Kind | Payload (abridged) |
|------|--------------------|
| `core.value` | `{ "value": any, "type"?: string }`: the `dump()` of a value. `type` is the source-language type name. |
| `core.log` | `{ "message": string, "fields"?: object, "logger"?: string }` |
| `core.text` / `core.html` / `core.json` | `{ "content": string \| any }` |
| `core.table` | `{ "columns"?: string[], "rows": any[][] \| object[] }` |
| `core.exception` | `{ "class": string, "message": string, "frames": Frame[], "cause"?: <exception>, "test"?: { "name": string, "runner"?: string, "file"?: string, "line"?: int, "expected"?: any, "actual"?: any, "phase"?: string } }` (`test`: a failing test, labelled `test failed`) |
| `core.trace` | `{ "frames": Frame[] }` |
| `core.measure` | `{ "name": string, "duration_ms": number, "memory_bytes"?: int }` |
| `core.markdown` / `core.mermaid` | `{ "content": string }` |
| `core.separator`, `core.clear` | `{}` |
| `core.screen` | `{ "name": string, "color"?: string }` |
| `core.update` | `{ "target": <event id>, "meta"?: object, "hidden"?: bool, "removed"?: bool }`. It modifies an earlier event and is not a feed item. The target may arrive later than the update. The server buffers unresolved updates for 5 s. |
| `sql.query` | `{ "sql": string, "bindings"?: any[], "duration_ms"?: number, "conn"?: string, "rows"?: int }` |
| `http.request` | `{ "method", "url", "status"?, "headers"?, "body"?, "duration_ms"? }` |
| `llm.call` | `{ "provider", "model", "messages", "tools"?, "output", "usage": {input, output, cache_read?, cache_write?}, "cost_usd"?, "latency_ms"?, "stop_reason"? }` |
| `core.span` | `{ "name", "kind", "duration_ms", "status": "ok\|error\|unset", "status_message"?, "attributes"?, "events"? }`: a generic trace span. Still accepted; the OTLP receiver now sends spans as `core.measure` (docs/mappings/otlp.md) |
| `agent.step` | `{ "agent"?, "session", "input"?, "output"?, "status" }` |
| `agent.tool_call` | `{ "tool": string, "args": any, "result"?: any, "error"?: string, "duration_ms"? }` |

`Frame = { "file"?, "line"?, "col"?, "fn"?, "class"?, "vendor"?: bool, "snippet"?: {start, lines[]}, "vars"?: {name: string} }`

`vars` (optional, additive) holds what a frame held when the exception was thrown, as short reprs
keyed by name (`{"currency": "'gbp'", "amount": "1250"}`): the locals of the innermost frame of the
program's own code, and the arguments of the frame that called it (Node gives that frame's locals).
SDKs keep them to about 300 bytes in all and hide secret-looking names; the server's redaction runs
over them like any payload. The Python SDK reads them from the traceback, PHP from the trace's
arguments (the global prepend sets `zend.exception_ignore_args=0`), Node through an inspector session
on the program's own thread (`GLINT_LOCALS=0` turns it off). The browser script sends none:
JavaScript exposes no frame values without a debugger.

## 5. Control plane

Control events (`ctl.pause`, `ctl.resume`) are stored like any other event, so history shows who paused what
and who answered. Pause state lives in the daemon's memory. After a restart, a waiting client gets `404` and
continues.

### 5.1 Pause

1. The client sends an envelope `{"id": "<ulid>", "kind": "ctl.pause", "payload": {"reason"?: string, "timeout_s"?: int}}`.
2. The client long-polls `GET /v1/ctl/<id>`. The server holds the request up to 30 s and returns `204` when
   the hold expires. The client re-polls.
3. When resumed, the server returns `200 {"action": "continue", "value"?: any}` or `200 {"action": "stop"}`.
   `404` means the pause is unknown (the daemon restarted), so the client continues.
4. Anyone may answer: the UI, an agent (MCP `glint_pauses` with `id`), or
   `POST /v1/ctl/<id>/resume {"value"?: any, "stop"?: bool}` (`409` if already answered).
   The answer is recorded as `ctl.resume {target, action, value?, by}`.
   `GET /v1/ctl` lists pauses still waiting.
5. Clients MUST give up after `timeout_s` (default 300) and continue. Clients SHOULD skip pauses when
   `CI=true`, unless `GLINT_FORCE_PAUSE=1` is set.

### 5.2 Wait for (server-side, used by MCP and CLI)

`GET /v1/wait?filter=<expr>&timeout_s=60` returns the first matching envelope, or `204`.

## 5.3 MCP

`POST /mcp` speaks the Model Context Protocol (Streamable HTTP, JSON responses). Tools:
`glint_last_error`, `glint_problems`, `glint_events` (with `id`: one event in full), `glint_runs`,
`glint_wait_for` (with `expect`: the check of `POST /v1/expect`), `glint_callers`, `glint_fragile`
(with `tree`: the code map), `glint_pauses` (with `id`: resume or stop), `glint_show` (content, or
`id` + `note` to annotate, or `clear`), and `glint_llm` (`action`: `calls`, `candidates`, `add`,
`datasets`, `export`; §7.1). `glint_last_error action=test` writes a regression test for the newest
failure (or `id`, `run`; `runner`), and `glint_runs run=… action=curl|replay` prints or resends a
recorded request (§7.3). Each description starts with when to call it. The names used before
0.1.10 (`glint_event`, `glint_expect`, `glint_resume`, `glint_annotate`, `glint_clear`,
`glint_code_map`, `glint_llm_calls`, `glint_eval_candidates`, `glint_eval_add`, `glint_eval_list`,
`glint_eval_export`) are not listed but still answered. `glint_last_error` and `glint_problems`
report program failures only (§7), and `glint_runs` lists program runs, not agent sessions. `glint mcp` serves
the same tools over stdio. Agent annotations are `core.update` events with `meta.note`.

The answer to `initialize` carries an `Mcp-Session-Id` of the form `glint-<n>-<client name>`;
clients send it back, and every tool call is recorded in the agent activity log (§7) under that
client.

Tools that take `project` default to the caller's project, and every reply starts with
`Project: <name> (<how it is known>)`. The caller's project comes from, in order: the tool's
`project` argument (`"*"` means all projects); the `X-Glint-Project` header (`glint mcp` sends its
working directory's project, and `X-Glint-Root` with the directory itself, which `glint_fragile`
indexes); the `project` query parameter (`/mcp?project=shop`); the client's
workspace roots. For the last, the first tool call of a session whose project is unknown is
answered as `text/event-stream` when the client accepts it: first a `roots/list` request (id
`glint-roots-<n>`), then the tool's reply once the client has POSTed its answer (or after 2 s).
The first root's git repository (else its folder name) is the project, kept per session until
`notifications/roots/list_changed`. With no project known and events from several projects, read
tools answer with the list of recent projects instead of mixing their events.

## 6. Blobs

`PUT /v1/blobs` with raw bytes returns `{"ref": "blob://sha256:<hex>"}`. Payload fields may hold the ref.
Renderers fetch `GET /v1/blobs/sha256:<hex>`.

## 7. Reading

Each of these needs `X-Glint: 1` (§1).

| Endpoint | Purpose |
|----------|---------|
| `GET /v1/info` | server version, process id (`pid`), supported `v`, known kinds, enabled adapters |
| `GET /v1/runs?project=&limit=&agents=&trace=` | recent program runs, newest first by the time of their last event (`limit` up to 5000): `{run, project, kind, first, last, events, errors, last_id, file?, head?, name?, trace?}` (`kind`: `request`, `job`, `test` (named by a test summary such as `pytest: 2 failed, 41 passed in 3.2 s`), `script`, `browser` or `agent`; `errors`: program failures; `file`: the first event's calling file; `head`: its first log line; `name`: the name of the root `core.measure` it ended with, else its first event's label). A run every event of which came from a coding agent (`origin.lang = "agent"`) is an agent session: left out unless `agents=only` (sessions only) or `agents=all`. `trace`: the W3C trace of the run (§7.4); `trace=<32 hex>` lists only that trace's runs, in every project |
| `GET /v1/projects` | every project with stored events, most recently active first: `{project, kind, runs, failing, problems, sessions, last, includes?, pinned, hidden}`. `kind`: `repo` (a git repository), `named` (named by the client, no folder known), `elsewhere` (a folder outside any repository), `system` (every run's code is system code: events stored before system code stopped naming projects, or system tools' crashes recorded with `system_crashes` on) or `agent` (agent sessions only). `runs` and `failing` count program runs; `problems` is the open problems (§7.1); `includes` lists names shown as part of this project (a web server process that served both a folder and a subfolder of it, such as a WordPress site and its `wp-admin`) |
| `POST /v1/projects/<name>` | `{pinned?, hidden?}`: pin or hide a project in the project menu; returns `{project, pinned, hidden}` |
| `POST /v1/projects/<name>/clear` | deletes every event of the project and of the names it includes: `{removed}` |
| `GET /v1/problems?project=&days=7&signature=&limit=100` | failures grouped by signature (§7.1), most recently seen first: `{problems: [{signature, project, title, kind, count, runs, first, last, last_id, last_run, file?, line?, system?}]}` (`days=0`: everything kept). Failures expected in a passing test run are left out; `expected=true` lists only those |
| `GET /v1/tests?project=&id=&run=&limit=20` | test commands a coding agent ran that exited 0 while programs recorded failures, newest first: `{tests: [{id, project, command, cwd?, started, ended, source, session?, runs, failures: [{signature, title, kind, count, last_id, file?, line?, new}]}]}`. Those failures carry `meta.expected` (the test run's `id`), except a failed test (`label: test failed`) and failures in a run whose test summary counts failures or errors: the shell may say 0 (`| tail`, `|| true`) while the tests failed; `new`: no earlier passing test run of the project had that signature. `id`: one test run; `run`: those with a failure from that run |
| `GET /v1/source?event=&frame=` | the lines around an event's call site, or around `payload.frames[frame]`: `{file, line, start, lines}`. Only files an event names, or `?project=&file=&line=` for a source file of the project's checkout that the fragile map indexed (ADR 0006). |
| `GET /v1/fragile?project=&root=&path=&limit=&cached=` | the fragile code map (`docs/design/fragile-map.md`): `{project, root, root_from, files, git, truncated, pending, indexed_at, failures, window_days, headline, more, spots: [{path, score, parts: {runtime, churn, fan_in, untested}, reasons, failures, broke_here, slow_queries, last_failure?, last_event?, last_frame?, last_line?, last_what?, events, commits, last_change?, fan_in, tested, lines, functions: [{name, line?, failures, tested}], indexed}], text}`. `root`: a folder of the project's checkout (else the newest event's); `path`: one file's detail or a folder prefix; `cached=1` never waits for indexing (`pending` says one is running); `text` is what `glint_fragile` returns. |
| `GET /v1/codemap?project=&root=&path=&cached=` | every source file of the project's checkout (or under the folder `path`), sorted: `{project, root, root_from, git, pending, indexed_at, headline, counts: {high, medium, low}, truncated, files: [{path, level?, test?, lines?, spot?}], text}`. `level` is `high` (broke there), `medium` (on a failing stack, slow queries, or score ≥ 7) or `low` (score ≥ 5); `spot` is that file's `/v1/fragile` entry. `text` is what `glint_fragile tree=true` returns. |
| `GET /v1/graph?project=&root=&file=&symbol=&depth=` | the call and import graph (tree-sitter, ADR 0007). With `file`: `{file: {path, parser, imports, imported_by, functions: [{name, line, end_line, kind, failures, tested, failing_callers, callers: [link], callees: [link]}], top_level: [link], failures}}`. With `symbol` (`fee_for`, `Pricing.fee_for`; with `file`, only that file's): `{symbol: [{name, file, line, failures, callers, callees}]}`, callers and callees `depth` hops out (1–3). A link is `{name?, file, line, at, ambiguous?, failures?, depth?}`; `failures` are runtime failures Glint saw in that function. Also `{project, root, root_from, pending, stale, note?, text}`; `stale`: the index was loaded from disk and is being checked against the files. `text` is what `glint_callers` returns. |
| `GET /v1/failures/file?project=&file=&days=` | how often a source file failed in the last `days` (default 7, at most 90): `{count, days, last: {id, what, line, minutes_ago, values} \| null}`. A failure counts when any app frame of its stack is that file (a browser frame, a URL, by its path's end). What `glint hook` tells an agent that opens or edits the file. |
| `GET /v1/graph/failure?id=&root=&wait_ms=` | what the code index says about failure `id`: `{lines, origin?, pending}`, at most two lines (`origin` is the second alone, what the failure report shows): the failing function's callers with file:line (those on the stack marked), and, when the failing line dereferences or keys on one of its parameters, what the callers pass for it. Waits up to `wait_ms` (default 300, at most 2000) for a first index, else `pending: true` and no lines. glintd also refreshes the index of a checkout whenever a failure with a stack arrives from it. `glint hook` appends these lines to its PostToolUse failure report; `glint_last_error` includes them. |
| `POST /v1/open?event=&frame=&editor=` | opens that place in the editor (vscode, cursor, windsurf, zed, phpstorm, idea, webstorm, pycharm, sublime; default `GLINT_EDITOR`, else the first installed) |
| `POST /v1/expect` | `{expect: [..], ordered?, no_errors?, project?, run?, after?, lookback_s?, timeout_s?}` returns `{pass, steps: [{expect, met, matched, needed, events}], failure?, events_seen, report}`. It waits until decided or timeout (syntax: `crates/glint-core/src/expect.rs`). |
| `GET /v1/editors` | editors found on this machine, the default first |
| `GET /v1/replay?run=&project=` | the request a run recorded (§7.3): `{run, project, event, method, url, status, curl, fill: [{name, at}], body_note, safe, replayable, why_not, replays: [{run, status, duration_ms, ts, id}]}` |
| `POST /v1/replay` | `{run, project?, fill?: {NAME: value}, confirm?}` sends that request again to this machine (§7.3): `{run, replay_of, status, duration_ms, content_type, body, body_truncated, event}`; 409 `{error: needs_values, fill}` or `{error: needs_confirm, method}`, 400 `{error: refused, message}` |
| `GET /v1/testgen?run=&id=&runner=&what=` | a regression test as text (§7.3): `{what, runner, runners, filename, code, run, event}` |
| `GET /v1/events?run=&kind=&level=&q=&failures=&expected=&since=&limit=` | query; `expected=false` leaves out failures expected in a passing test run, `expected=true` keeps only them (with `failures` and no `expected`, they are left out); `q` is full text over the kind, label, source file and every distinct key, string and number in the payload (the first 256 KB of that text); `failures=true`: program failures only (§7.1). With `project`, the names that project includes count too |
| `GET /v1/events/<id>` | one envelope |
| `GET /v1/stream?filter=` (WebSocket) | live envelopes |
| `GET /v1/agents/stats?days=7&project=&within_min=10` | what coding agents did with Glint (`glint-core/src/agents.rs`): `{since, within_min, totals, groups: [{day, project, agents: {name: {sessions, calls, hooks}}, tools: {tool: n}, calls, call_errors, calls_with_failures, result_bytes, hook_context, hook_failures, stop_guard, stop_fixed, stop_explained, failures, read, read_in_time, told, median_read_s?, failed?: [{id, run, ts, read_by?, read_s?, told}]}]}` (`failed` lists the newest 20 failures behind `failures`, so a view can link the count to them) |
| `GET /v1/agents/reads?run=` | which events of a run agents saw: `{reads: [{event, agent, ts, via}]}`, `via` is `mcp` (asked) or `hook` (told) |
| `GET /v1/agents/sessions?days=7&project=&limit=100` | coding-agent sessions, newest first: the run fields of `/v1/runs` plus `read_count` (distinct events the session was shown) and `read: [{id, run, project, kind, title, failure}]` (the newest three) |
| `POST /v1/agents/activity` | `glint hook` reports what it told the agent: `{agent, session?, project?, action: hook.context \| hook.stop_guard \| hook.stop_outcome, events?: [ids], detail?}` |

### 7.1 Failures and problems

A **failure** is an event of level error or worse that is not bookkeeping (`core.update`,
`ctl.resume`) and did not come from a coding agent (`origin.lang = "agent"`): an agent's failed
tool call is the agent's business and never counts as a program failure. Failures with the same
**signature** are one **problem**: for `core.exception`, the class and where it was thrown
(`origin.file` and `origin.fn`, else the line); for anything else, the kind, the message (or
`error`, `reason`, `title`, `name`) with numbers, long hex ids and quoted values blanked, the URL
without its query, and where it was reported. A problem is open while it was seen in the last 7
days. Rules: `crates/glint-core/src/grouping.rs`.

**Handled errors.** An error the program caught and logged (`logger.exception()`, `console.error`
from the app's own code, a Monolog record at error level, an error line in a file read by `glint
tail`) carries `meta.handled: true` on top of level `error` or `fatal`. It is a failure and groups
into a problem by signature like any other; it is not a crash. Problems lists it with "handled:
caught and logged, not a crash" (`handled: true` in `/v1/problems` when the problem's newest
occurrence is handled), and the status line's "what needs you" leaves it out. Only error level and
worse is captured this way: info, debug and warning records are not collected by default.

**Test failures.** A failing test is a `core.exception` labelled `test failed` with `payload.test`
(§4). Passing tests are never sent one by one; a test run ends with one root `core.measure` whose
`payload.test` holds `runner`, `failed`, `errors`, `passed` and `skipped`, and whose name
(`pytest: 2 failed, 41 passed in 3.2 s`) makes the run's kind `test`. The summary has no error
level: the failing tests are the failures.

Agent activity is stored next to the events, pruned with them (none outlives the oldest event),
and never sent anywhere.

### 7.1 Eval datasets

An eval case is a copy of an `llm.call`'s input (`provider`, `model`, `system`, `messages`, `tools`,
`params`) and its recorded outcome (`output`, `stop_reason`, `error`, `usage`, …), saved under a
dataset name (letters, digits, `-`, `_`, `.`; 1–64 chars) with a `label` (`fail`: the recorded
answer is wrong, `pass`: it is right, `unlabeled`) and an optional `note`. Cases are not pruned with
events; a call is saved at most once per dataset. Inputs were already redacted at ingest.

| Endpoint | Purpose |
|----------|---------|
| `GET /v1/evals?project=` | datasets, most recently added to first: `{datasets: [{dataset, cases, fail, pass, last}]}` |
| `GET /v1/evals/<dataset>?project=` | its cases, oldest first, as export lines (below): `{cases: [..]}` |
| `POST /v1/evals/<dataset>` | `{ids: [llm.call ids], label?, note?}` returns `{added, skipped: [why]}` |
| `DELETE /v1/evals/<dataset>?id=` | removes one case, or the whole dataset without `id`: `{removed}` |

Export line (`glint eval export`, one per line of JSONL):
`{id, input: {provider?, model?, system?, messages, tools?, params?}, reference?: {output?, stop_reason?, error?, usage?, latency_ms?, cost_usd?, response_model?}, label, note?, source: {event, project, dataset}}`.

`glint eval replay <dataset> --model <m>` sends each case's text messages to Anthropic or an
OpenAI-compatible API with the user's own key (it asks first), and records each answer as an
`llm.call` in run `eval:<dataset>:<model>:<time>` whose `parent` is the recorded call and whose
payload has `eval: {dataset, case}`. Nothing else in Glint calls a model.

### 7.3 Replay and tests from a run

**What is recorded.** The root `core.measure` of a request run (Laravel, Django, Flask, FastAPI,
Starlette, Express, Next.js, `node:http`, and an OpenTelemetry server span), and WordPress's
`request` log, carry `method`, the full `url` and `request`:
`{headers: {name: value}, body?, body_encoding?: "base64", body_truncated?, body_bytes?, body_skipped?}`.
The body is kept up to 64 KB (`body_truncated` and `body_bytes` say when it was cut); a body that is
not UTF-8 is base64; multipart uploads are left out (`body_skipped: "multipart"`). Python's
ASGI apps keep only the body the app read (`body_skipped: "not read by the app"` otherwise).
OpenTelemetry spans give headers only when their instrumentation records `http.request.header.*`,
and never a body. glintd redacts secrets in headers, URL and body like anywhere else
([secrets](secrets.md)) before storing them.

**Placeholders.** A value glintd redacted is never sent or printed as `[redacted]`. Each one is a
named placeholder: the header's name for a header (`AUTHORIZATION`), the key before it in a URL or
body (`PASSWORD` in `"password": "[redacted]"` or `password=[redacted]`), else `BODY_SECRET`; a
second one with the same name gets `_2`. In curl a placeholder is `${NAME:?redacted by Glint, set
NAME}`, which stops the command until the variable is set. In a generated test it is read from the
environment and the test stops with a message naming it when unset.

**Safety rules of a replay.**

- Only this machine: the recorded URL's host must be `localhost`, a `*.localhost` name,
  `127.0.0.0/8`, `::1`, `0.0.0.0` or `host.docker.internal` (sent to 127.0.0.1 with the recorded
  Host header). The check reads the URL as written, with no DNS lookup, so a name that resolves to
  127.0.0.1 elsewhere is still refused. Only `http://`; URLs with credentials are refused.
- Only requests recorded here: an event from the remote or phones listener (`meta.glint_via:
  "remote"`, §1.1) is refused, since its loopback meant the container or phone and its sender
  could aim it at another service on this machine. `GET /v1/replay` still prints its curl.
- Redacted values must be filled in (`fill`); they go to the app in that one request and are not
  stored. The app's SDK records the replayed request again, and redacts it again.
- Methods other than GET, HEAD and OPTIONS need `confirm: true`. The window asks first; agents are
  told to ask the user.
- `POST /v1/replay` needs `X-Glint: 1` like every other change; pages of local dev servers cannot
  call it, and the remote and phones listeners do not serve it.
- Hop-by-hop headers (`Host`, `Content-Length`, `Connection`, `Transfer-Encoding`, `Accept-Encoding`,
  `Proxy-*`) are set again by glintd, not replayed. A header value with a line break is refused.
- glintd waits 3 s to connect and 30 s for the answer, and keeps the first 1 MB of it.

**The replay's run.** glintd names a new run `replay-<ulid>` and sends it with the request as
`X-Glint-Run`, with `X-Glint-Replay-Of: <original run>`. The Python, Node and PHP SDKs record the
request in that run and add `replay_of` to its root; they leave `X-Glint-*` headers out of what
they record. glintd adds a `core.log` labelled `replay` to the run, at level info, with `replay_of`,
`status`, `duration_ms` and the first 2000 characters of the answer. `replays` in
`GET /v1/replay` lists them for the original.

**Generated tests.** Text only: Glint never writes into the project. For a request run: pytest with
`requests`, Jest or Vitest with `fetch`, PHPUnit with Laravel's HTTP test helpers (`laravel`) or
with curl (`phpunit`); `APP_URL` overrides the recorded address; the test fails while the app
still answers 5xx (another recorded status is asserted as recorded). For an exception (or a
failing test) whose frame in the app's own code recorded values (`frames[].vars`): a unit test
calling that function with those values, which fails while it still raises. Parameters come from
the function's source (Python and JavaScript) or the recorded argument names (PHP); a value that
is not a literal (an object, a cut value) is left for the reader with what Glint recorded. Every
test names the Glint run in a comment. Without `runner=`, the runner is the project's choice
(`POST /v1/projects/{name}` `{"runner": "vitest"}`, `""` for automatic), else the runner Glint saw
run its tests, else its files, else its events' language; a unit test always uses a runner of the
failing code's language. The answer's `decided` says which (`GET /v1/project/defaults?project=`
returns every decided value: editor, runner, Agents window, docs language, each with `value`,
`source`, `confidence` and `why`).

Filter expression (shared by `/v1/stream`, `/v1/wait` and MCP): `kind:sql.* level>=warn project:shop-api "free text"`.

### 7.4 A page and the requests it made

The browser script makes one W3C trace id per page (32 lowercase hex digits), names its run
`browser-<trace>` (Electron renderers keep their own run) and puts `meta.trace` on the page's first
event. It adds `traceparent: 00-<trace>-<span>-01` to the page's fetch and XHR calls to its own
origin, and to the origins listed in the script tag's `data-trace-origins` (a header on another
origin makes the call need a CORS preflight that the API may refuse); a `traceparent` the page sets
itself wins. Server SDKs (PHP, and the Python and Node framework hooks) read that header and put
its trace id in `meta.trace` of the request run's first event (PHP) or root `core.measure`
(Python, Node). Any client may do the same: `meta.trace` is an ordinary `meta` key.

A run's `trace` (§7) is `meta.trace` of its first or last event. `GET /v1/runs?trace=` returns the
page's run and every run with an event naming the trace, so the window shows a page's requests
under the page and the page above each request (ADR 0008).

## 8. SDK requirements (conformance)

A client is conformant when it:

1. Never throws into or crashes the host program because Glint is down. It logs once, then stays quiet.
2. Never blocks the caller on network I/O, except for `pause`. It uses a bounded queue. When the queue is full,
   it drops the oldest event and counts the drops, reported as `meta.dropped`.
3. Captures `origin.file`, `line` and `fn` of the *user* call site, skipping its own frames.
4. Sets `origin.lang`, `origin.sdk`, and a stable `run` per process (or per request in frameworks).
5. Serialises non-JSON values faithfully: cyclic refs as `{"$ref": "..."}`, binary as base64 with
   `{"$bin": ...}`, special floats as strings, and depth or size limits with `{"$truncated": true}`.
6. Is disabled by default in production (`GLINT_ENABLED`, then `production`, `prod` or `live` in
   `APP_ENV`, `ENV`, `ENVIRONMENT` or the ecosystem's own variable; spec/conformance/README.md).
7. Passes `glint conformance -- <command running its conformance program>`: every scenario in
   `spec/conformance/scenarios.json`, plus the unreachable-server and `GLINT_ENABLED=0` runs.
   The SDK surface and exact rules are in `spec/conformance/README.md`.
8. Assigns a client `id` (ULID) to every event, so fluent calls (`.label()`, `.red()`, `.hide()`) can target it
   with `core.update`.
9. When `GLINT_URL` is not a loopback address (a container's host, a phone on Wi-Fi), replaces the
   value of every key that looks secret (spec/secret-keys.txt: `pass`, `pwd`, `secret`, `token`,
   `api_key`, `auth` but not `author`, `cookie`, `session`, `credential`, `private`, `dsn`, `csrf`,
   `xsrf`) with `"[redacted]"` before the event leaves the machine,
   keeping numbers and booleans. glintd's own redaction still runs on everything it stores.

## 9. Foreign protocols

These are translated to envelopes. Mapping tables are in `docs/mappings/`: OTLP/HTTP traces and
logs, protobuf or JSON, plain or gzip, on the main port and on `127.0.0.1:4318` (who may send
without `X-Glint`: §1), including `gen_ai.*` semconv; and NDJSON stdin (`glint pipe`).
