# Mapping: OpenTelemetry (OTLP/HTTP) to Glint

Adapter: `crates/glint-ingest/src/otlp/` (decoding, mapping, `stack.rs` for stack traces) and
`crates/glint-server/src/otlp.rs` (receiver). It answers on glintd's own port (`127.0.0.1:23600`)
and on the standard OTLP port `127.0.0.1:4318` (`GLINT_OTLP_ADDR`; `off` disables that one, and it is
skipped if a collector owns the port). Routes: `POST /v1/traces`, `POST /v1/logs`, and `POST
/v1/metrics`, which answers 200 and keeps nothing. Bodies are protobuf (`application/x-protobuf`, the
SDK default) or JSON, plain or `Content-Encoding: gzip`. gRPC is not taken. Programs on this machine
need no `X-Glint` header; browsers can never post OTLP (docs/PROTOCOL.md §1).

```bash
OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:23600 OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf ./app
```

Verified on 2026-11-29 with `python3 examples/otel/check.py`: a Go 1.27 service with otelhttp 0.72,
the OTel Go SDK 1.47 and the slog bridge (protobuf, gzip), and a Flask app under
`opentelemetry-instrument` with the Flask, sqlite3 and logging instrumentations (protobuf). The Java
agent part of the check did not run here (no Java runtime); Java, .NET and Ruby stack formats are
covered by unit tests only. GenAI spans were verified on 2026-11-27 with the Python SDK 1.45.2.

## Envelope fields

| OTel | Glint |
|------|-------|
| trace id | `run = "otel-<trace_id>"` |
| span id / parent span id | `id = "otel-<span_id>"`, `parent = "otel-<parent>"` |
| start time | `ts` |
| resource `service.name` | `project`; the SDK's placeholder `unknown_service…` is no name, and the git repository of `origin.cwd` names it instead |
| resource `process.working_directory`, else the folder of `process.executable.path` (not a temporary build or a runtime's own folder) | `origin.cwd` |
| resource `telemetry.sdk.language` / `.name` / `.version` | `origin.lang`, `origin.sdk = "<name>/<version>"` |
| resource `process.runtime.*` (else `telemetry.sdk.language`), `host.name`, `process.pid` | `origin.runtime`, `host`, `pid` |
| `code.file.path` / `code.filepath`, `code.line.number` / `code.lineno`, `code.function(.name)` | `origin.file`, `line`, `fn` |
| scope name | `origin.scope`; `origin.via = "otlp"` |

## Spans

One export is mapped at once. Spans whose parent is in the export come first (by end time), roots
last, so a run ends with its root and is named by it, like a framework request (docs/mappings/frameworks.md).

| Span | Kind | Notes |
|------|------|-------|
| has `gen_ai.*` and operation `chat` / `text_completion` / `generate_content` / `embeddings` / none | `llm.call` | see below |
| `gen_ai.operation.name = execute_tool` | `agent.tool_call` | `tool`, `args` (JSON-parsed), `result`, `tool_use_id` |
| `invoke_agent` / `create_agent` | `agent.step` | `agent`, `model` |
| `db.query.text` / `db.statement` | `sql.query` | `sql`, `duration_ms`, `conn` = `db.system(.name)`, `db` = `db.namespace` / `db.name`, `rows`; status error: `error` and level `error` |
| client span (`kind` 3) with `http.request.method` / `http.method` and status 4xx, 5xx or span status error | `http.request` | `method`, `url`, `status`, `error` (`error.type` or the status message), `duration_ms`; level `warn` for 4xx, else `error` |
| root span (no parent) | `core.measure`, the run's root | `name`: for HTTP `GET /orders/{id} → 500` (route from `http.route`, else from a span named `GET /route`, else the path); `method`, `url`, `route`, `status`, `duration_ms`, `span_kind`, `error`, attributes (minus `code.*`), events. `meta.label` names the runtime: `Go (OpenTelemetry)`, `Java (OpenTelemetry)`, `.NET (OpenTelemetry)` and so on. Level `error` for a server status 5xx or span status error |
| any other span | `core.measure` in the call tree | the same fields; a client call reads `GET api.example.com/v1/x → 200`. Level `error` for span status error only when no exception was recorded in its trace in the same export |
| event `exception` on any span | `core.exception` before the span | `class` = `exception.type`, `message`, `stacktrace`, `frames` (below), `parent` = the span; `origin` is the first frame of the app's own code. The same class and message in one trace is kept once (agents record it on every span it crossed). `exception.escaped = false` is kept as `context.escaped` |

The `code.*` attributes (`code.file.path` / `code.filepath`, `code.line.number` / `code.lineno`,
`code.function(.name)`) set `origin`.

### Stack traces

`exception.stacktrace` is text in the runtime's own format. Frames are read innermost first:

| Runtime | Lines | Library frames (`vendor: true`) |
|---------|-------|------|
| Java, Kotlin | `at com.shop.Cart.total(Cart.java:42)`, also with a module (`java.base/…`); stops at `Caused by:`. `file` is the path under the source root, `com/shop/Cart.java` | classes in `java.`, `javax.`, `jakarta.`, `jdk.`, `sun.`, `kotlin.`, `org.springframework.`, `org.apache.`, `io.opentelemetry.`, `io.netty.` and other common library packages |
| .NET | `at Shop.Cart.Total(Int32 id) in /src/Cart.cs:line 42`; frames without a file are skipped | `System.`, `Microsoft.` |
| Go | a function line, then a tab and `/path/cart.go:42 +0x1d` (`runtime/debug.Stack`, panics) | the module cache (`/pkg/mod/`), the Go root, `runtime` |
| Ruby | `/app/cart.rb:42:in 'Cart#total'` (also the older quote style and `from …`) | `/gems/`, `/rubies/`, `/lib/ruby/`, `vendor/bundle` |
| Python | `File "/app/x.py", line 42, in charge` | `site-packages`, `dist-packages`, the standard library |
| JavaScript | `at fn (file:line:col)` | `node_modules`, `node:` |

## `llm.call` from GenAI semantic conventions

| Attribute(s) | `payload` |
|--------------|-----------|
| `gen_ai.operation.name` | `operation` |
| `gen_ai.provider.name`, else `gen_ai.system` | `provider` |
| `gen_ai.request.model` (else response model) | `model`; also `meta.label` |
| `gen_ai.response.model`, `.id`, `.finish_reasons` | `response_model`, `response_id`, `stop_reason` |
| `gen_ai.usage.input_tokens` / `prompt_tokens` / `llm.usage.prompt_tokens` | `usage.input` |
| `gen_ai.usage.output_tokens` / `completion_tokens` / `llm.usage.completion_tokens` | `usage.output` |
| `gen_ai.usage.cache_read.input_tokens` / `cache_read_input_tokens` / `cached_tokens` | `usage.cache_read` |
| `gen_ai.usage.cache_creation.input_tokens` / `cache_creation_input_tokens` | `usage.cache_write` |
| `llm.usage.total_tokens` / `gen_ai.usage.total_tokens` | `usage.total` |
| `gen_ai.usage.cost` / `llm.usage.cost` / `gen_ai.cost` | `cost_usd` (only when the sender provides it) |
| other `gen_ai.request.*` | `params` |
| `gen_ai.system_instructions`, `gen_ai.tool.definitions` | `system`, `tools` |
| span duration | `latency_ms` |
| status error | `error` = status message |

Messages, first match wins:

1. `gen_ai.input.messages` / `gen_ai.output.messages` (current conventions; JSON strings are parsed).
2. Span events `gen_ai.<role>.message` (`content`) and `gen_ai.choice` (`message`, `finish_reason`).
3. OpenLLMetry attributes `gen_ai.prompt.<i>.<field>` / `gen_ai.completion.<i>.<field>`.

Glint does not ship model prices. Cost appears only when the instrumentation reports it.

## Logs

Glint is not a log store, so records are filtered (docs/capture.md):

| Record | Becomes |
|--------|---------|
| severity ERROR or FATAL (number 17 and up, or the text) with `exception.type` / `exception.stacktrace` | `core.exception` labelled `logged`, `meta.handled: true`, `context.log` = the body, `context.logger` = the scope; `origin` from its first app frame. Inside a trace it is held 7 seconds and dropped when that trace recorded an exception of the same class on a span: that is a framework logging the crash it is about to answer with a 500 |
| severity ERROR or FATAL without an exception | `core.log` with `meta.handled: true` |
| INFO or WARN inside a trace (with a trace id) | `core.log`, at most 100 per trace in one export |
| GenAI events (`event_name` `gen_ai.*`) inside a trace | `core.log` |
| anything else (below INFO, or outside a trace) | dropped |

The body becomes `message` (non-strings as JSON), attributes (minus `code.*` and `exception.*`)
become `fields`, the scope name `logger`. `event_name` is kept in fields and as the label. Trace and
span ids link the record to its span (`run`, `parent`).
