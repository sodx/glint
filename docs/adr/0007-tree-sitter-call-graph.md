# 0007: The code map parses with tree-sitter and keeps a call graph

## Status
Accepted · 2026-11-28. Supersedes the "lexical, no tree-sitter" part of ADR 0006; the rest of 0006
(which checkouts glintd reads, `glint-index` owns language knowledge) stands.

## Context
The fragile map ranked files with a regex scanner and name mentions. Users asked for a real call
graph in the code map (who calls this function, what does this file import, in every language)
that stays current as files change. Name mentions cannot tell a call from a comment, and give no
caller/callee pairs.

## Decision
- `glint-index` parses with the `tree-sitter` crate and 18 grammar crates (Rust, Python,
  JavaScript, TypeScript, TSX, PHP, Go, Java, Kotlin, Scala, C#, C, C++, Ruby, Swift, Elixir, Lua,
  Bash). Definitions and references come from each grammar's `tags.scm`; Kotlin, Scala and Bash
  ship none, so `parse.rs` carries small queries for them. Imports are one regex per language.
  Languages without a grammar keep the regex scanner and the name-mention fallback.
- Calls resolve by name, nearest first (same file, imported files and what barrels such as
  `lib.rs` / `index.ts` import, then a unique name in the repository); 2–5 candidates give
  ambiguous edges; calls on a value with a short or universal name (`.map()`, `default()`) never
  resolve beyond the file's direct imports. Fan-in and "a test reaches it" come from this graph.
- Auto-update without a watcher: every request (at most every 2 s) starts a background refresh
  that re-lists the files and re-parses only those whose size or mtime changed. Requests never
  wait; they get the last index. The index is saved per checkout under `~/.glint/index/` and
  loaded at start (marked `stale` until a refresh confirms it).
- Every grammar is in the default build (one binary that works on any repository). The five
  biggest less common ones (C#, Swift, Scala, Kotlin, Elixir: ~18 MB) are cargo features under
  `extra-languages`, so `cargo build -p glintd --no-default-features` makes a smaller glintd.

## Consequences
- Each grammar is C compiled into glintd: a clean release build takes longer and the binary is
  bigger (numbers in the design doc).
- Name resolution, not type resolution: a method call can still land on the wrong definition;
  ambiguous edges are marked, and the UI and agents show them as such.
- A file watcher (`notify`) would notice edits before the next request; the mtime check was
  chosen because glintd answers on request anyway and it needs no OS-specific code.
