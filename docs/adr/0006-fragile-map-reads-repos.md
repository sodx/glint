# 0006: glintd indexes the git checkouts that events point into

## Status
Accepted · 2026-11-28. Extends the rule in `glint-server/src/source.rs` ("only files an event names").

## Context
The fragile map (`docs/design/fragile-map.md`) ranks a project's files by runtime failures plus a
static map of the repository (definitions, references, tests) and git churn. Until now glintd read
only the single files that events named. A map needs the whole checkout, and it needs language
knowledge (what a function definition looks like), which must stay out of `glint-core`
(invariant 2).

## Decision
- New crate `glint-index` (depends on `glint-core` only; `glint-mcp` and `glint-server` depend on
  it). It owns the lexical indexer (regex per language family, no tree-sitter), the git churn
  reader (the `git` binary, optional), the runtime-signal collection over `Hub` queries, the score
  and the compact text projection.
- glintd reads a checkout only when it is (a) the root of a git checkout that an event of the project
  points into, or (b) a root the caller names that is a git checkout of the same project. It reads
  tracked source files under size caps and runs `git log`/`git rev-parse` there; nothing else.
- Indexing runs on blocking threads, never on ingest; results live in an in-memory cache keyed by
  checkout and `HEAD`.
- `/v1/source` and `/v1/open` accept `project` + `file` for files of an indexed checkout.

## Consequences
- The map is approximate (name-based references). Good enough to rank; not a navigation index.
- No new native dependencies; works without git (no churn).
- A request may take a second on first use for a large repository; the hook path never waits.
- Supersede this ADR if Glint gains a real code index (tree-sitter or an external graph).
