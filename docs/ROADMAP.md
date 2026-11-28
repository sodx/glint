# Roadmap

Each milestone ends with something a person can use. The order is a guide, not a contract.

## M0: Skeleton ✅ done 2026-11-27
- Cargo workspace with `glint-protocol`, `glint-core`, `glint-store-sqlite`, `glint-ingest` (native
  only), `glint-server`, `glintd`.
- `spec/envelope.schema.json` and schemas for `core.value`, `core.log`, `core.exception`.
- `POST /v1/events`, `GET /v1/events`, `/v1/stream` WebSocket.
- Minimal UI: live feed, JSON tree renderer, exception renderer.
- Done when: `curl -d '{"kind":"core.value","payload":{"value":42}}' :23600/v1/events` shows up live.
- Shipped extras: `core.update` folding, sandboxed `core.html`, table/SQL/measure renderers,
  Host/Origin guard, read-your-writes ingest. The UI is one dependency-free HTML file for now.

## M1: Useful daily (current target)

- ✅ `glint` CLI: `send`, `pipe`. `tail` (log files) is still to do.
- ✅ SDKs: JS/TS, Python, PHP, each passing 20/20 on conformance suite v1 (`glint conformance`).
- UI moves to Vite and TS; screens, configurable open-in-editor scheme, markdown rendering.
- Retention (count and age) and `glint clear`.

## M2: Agents (in progress)
- ✅ `glint-mcp`: runs, events, event, last_error, wait_for, pauses, resume, annotate, show,
  clear, over HTTP `/mcp` and stdio `glint mcp` (ADR 0004).
- ✅ Tool list folded to 10 (each description says when to call it); `glint hook` reports what
  failed after each Bash command and counts only the agent's own checkout (`docs/benchmarks/mcp.md`).
- ✅ Control plane: pause/resume from UI, MCP and API; JS `glint.pause()`.
- `glint.pause()` in the Python and PHP SDKs.
- ✅ Agent-hooks adapter (Claude Code) → `agent.*` kinds (`docs/mappings/claude-code.md`).
- Tree view of agent steps → tool calls in the UI (events carry `parent` already).
- ✅ Fragile code map (`glint-index`, ADR 0006): files ranked by runtime failures, churn, fan-in
  and test mentions; Fragile view (`f`), MCP `glint_fragile`, `GET /v1/fragile`, `glint fragile`,
  one line in Claude Code's session start; Code map view (tree with fragile files marked),
  `GET /v1/codemap`, MCP `glint_fragile tree=true`; tree-sitter call and import graph in 18 languages with
  incremental re-parse and an on-disk index (ADR 0007), `GET /v1/graph`, MCP `glint_callers`. Next: fan-in from graphify / codebase-memory when present,
  function-level churn, score history.

## M3: LLM observability (in progress)
- ✅ OTLP/HTTP receiver (protobuf + JSON) with `gen_ai.*` → `llm.call` (`docs/mappings/otlp.md`).
- ✅ OTLP on glintd's own port for any language: runs, call trees, SQL, exceptions with Java, .NET, Go, Ruby, Python and Node stacks, error logs (`examples/otel/check.py`).
- ✅ LLM card in the UI (transcript, tokens, latency, cost when reported); MCP `glint_llm` (was `glint_llm_calls`).
- ✅ Eval datasets from recorded calls: MCP `glint_llm` actions candidates / add / datasets / export,
  `/v1/evals`, `glint eval list|add|export|rm|replay` (replay: Anthropic or OpenAI-compatible, text only).
- Eval next: replay tool definitions and tool results; grade replays (rules, then opt-in LLM judge);
  compare two replay runs side by side in the UI.
- Prompt diff between two calls; user price table for cost; gzip bodies.
- SDK helpers for wrapping Anthropic/OpenAI clients directly.

## M4: Desktop
- Tauri app: tray badge, notifications, mini feed, global hotkey, auto-update, signed macOS build.

## M5: Breadth
- SDKs: Go, Rust, Ruby, Java/Kotlin, C#, Elixir.
- Integrations: Laravel, Django, Flask, FastAPI, Express, Next.js and a Vite plugin are done
  (`docs/mappings/frameworks.md`); Rails and Spring are next.
- Renderer plugin loading for `x-*` kinds.
- `glint-ai`: explain exception, group, summarise run (local model by default).
