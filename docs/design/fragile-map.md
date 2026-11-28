# Fragile code map

Status: built 2026-11-28 (branch `feat/fragile-map`). ADR: [0006](../adr/0006-fragile-map-reads-repos.md).

## Why

Code-understanding tools (aide-rag, graphify, codebase-memory) map a repository from its text:
who calls what, which files are central. Glint knows something they cannot: what actually failed
when the code ran. The fragile map puts the two together and answers one question, for a human in
the app and for a coding agent over MCP: **where in this project is the next thing most likely to
break, and why do we think so?**

Goals:
- One ranked list of files (and, inside a file, functions), each with a score and the reasons in
  plain words: "failed 4× in 7 days (KeyError in `fee_for`, last 2 h ago)", "changed in 7 commits
  in 90 days", "used by 12 files", "no test mentions it".
- Visible in the app (a Fragile sheet, key `f`), readable by agents (`glint_fragile`), by scripts
  (`GET /v1/fragile`, `glint fragile`), and mentioned to Claude Code when it opens a file that
  failed at runtime.
- Works with nothing extra installed. Local only.

Non-goals: precise call graphs, type resolution, a code search engine, coverage from a test
runner. Anti-goals: slowing ingest; reading files outside a repository an event pointed into;
a long, noisy list that an agent pays tokens for.

## Approaches considered (static part)

1. **Own light lexical indexer** (chosen). A crate `glint-index` walks the repository (`git
   ls-files`, else a directory walk that skips vendored and build folders), finds definitions with
   one small regex family per language (fn/def/function/func/class/method), and keeps each file's
   identifier set. Fan-in = how many other files mention a file's distinctive definitions or its
   module name; "tested" = a test file (by path convention) mentions them, or the file has inline
   tests (`#[cfg(test)]`). No new dependencies beyond `regex`, builds in a second on a 5k-file repo.
   Imprecise by design: a name collision can count a false reference. For ranking, that is fine.
2. **tree-sitter per language.** Exact definitions and call sites, but one C grammar per language
   (10+ grammars, several MB of binary, C toolchain in every build), and the precision buys little
   for a ranking whose dominant term is runtime evidence. Revisit if the map grows into navigation.
3. **Read an existing index** (graphify `graphify-out/graph.json`, codebase-memory). Richer graphs
   when present, but optional third-party tools with their own formats and versions; the feature
   must work with nothing installed. A later reader can add their fan-in when the file exists.

Git churn comes from the `git` binary (`git log --since=90.days --name-only`). Without git, churn
is zero and the reply says so; nothing else breaks.

## Signals and score

Per file in the index (vendored, generated and non-source files are not indexed, so frames in
`node_modules` or `vendor/` never count):

| Signal | Source | Weight |
|---|---|---|
| Runtime failures `R` | events with level ≥ error in the project (exceptions, error logs, failed spans and queries; not agent tool errors), newest 2000 within 30 days. Each failure counts once per file: 1.0 where it broke (innermost in-repo frame, else `origin.file`), 0.25 for other in-repo frames on its stack. Times a recency factor `0.5^(age_h / 72)` (3-day half-life). Failed `glint expect` checks are failures already (they fail on a program error). | `4 · ln(1 + R)` |
| Slow queries | `sql.query` with `duration_ms ≥ 500` from the file: 0.3 each, same recency factor, added to `R`. | in `R` |
| Churn `C` | commits touching the file in 90 days, each `0.5^(age_d / 30)`. | `1.5 · ln(1 + C)` |
| Fan-in `F` | other non-test files of the same language family that mention the file's distinctive definitions or its module name. Distinctive: compound and ≥ 5 characters (`fee_for`, `addItem`) or one word of ≥ 7 (`Pricing`), claimed by ≤ 3 files, and mentioned by ≤ 20 % of the language's files (so `Args`, `done` or a stem like `runtime` do not count). | `0.75 · ln(1 + F)` |
| Untested | the file defines functions and no test file mentions it or them (inline tests count). | `+1` |

`score = 4·ln(1+R) + 1.5·ln(1+C) + 0.75·ln(1+F) + untested`, shown with one decimal. Logarithms
keep one very hot file from flattening the rest; the runtime weight makes "it failed this week"
outrank "it is big and busy". Files with score < 1 are not listed. Functions are listed per file
when they failed (from frame `fn`) or have no test reference, failing ones first.

Mapping event paths to repository files: absolute paths in frames point at whatever checkout ran
(a linked worktree, a container's `/srv/app`). The longest path suffix that names an indexed file
wins (`…/worktrees/x/crates/a/src/lib.rs` → `crates/a/src/lib.rs`); a bare file name only matches
when it is unique in the repository.

## Which repository

Project = git repository (ADR 0005). glintd finds the folder:
1. `root` passed by the caller (CLI: its working directory; MCP: the agent's workspace root from
   `roots/list`), accepted only when it is a git checkout whose project name is the asked one;
2. else the newest event of the project whose `origin.file`, `origin.cwd` or a frame lies in a git
   checkout on this machine.
No checkout found: runtime-only ranking by path, and the reply says why.

## Cost and caching

Indexing runs on a blocking thread, never on the ingest path. Results are cached per checkout in
memory, keyed by `HEAD` and refreshed when older than 10 minutes (stale results are served while
a rebuild runs). Caps: 20 000 files, 512 KB per file. Runtime signals are two store queries per
request. `cached=1` answers only from the cache (and starts a build), for the hook, which must not
wait.

## Surfaces

- `GET /v1/fragile?project=&root=&path=&limit=&cached=` → JSON (PROTOCOL §7).
- `GET /v1/source` and `POST /v1/open` also take `project=&file=` for a file of an indexed
  checkout (a fragile row with no event).
- MCP `glint_fragile {project?, path?, limit?}`: one line per file, under ~150 bytes, default 10
  (max 50); `path` gives one file's functions and up to 5 failing event ids.
- `glint fragile [path] [-p project] [--limit] [--json]`.
- `glint hook`: no longer at session start (round 3 of docs/benchmarks/mcp.md: agents never acted
  on it). When an agent opens or edits a file that failed lately, one line names its failures
  (`GET /v1/failures/file`).
- UI: Fragile sheet (`f`, header button, palette). Answer first: one sentence on top (what fails
  most, or "nothing failed in 30 days, ranked by churn and tests"), then one row per file: score,
  path, reason chips; failing rows open their last failure, every row can open the file in the
  editor. Component in `/gallery`.

## Code map view

The same evidence as a tree: `GET /v1/codemap` lists every indexed file with a level (`high` where
something broke; `medium` on a failing stack, with slow queries, or score ≥ 7; `low` for score ≥ 5),
so a young repository where every file churns is not painted all over. The Fragile sheet has a
Ranking / Code map switch; folders with a high or medium file start open, single-child folder chains
are folded, a marked file opens its ranking row in place, a plain one opens in the editor. MCP
`glint_code_map {project, path?}` prints folders with their file counts and only the marked files,
sums the quiet folders in one line, and lists one folder in full when `path` names it.

## Call graph (tree-sitter, ADR 0007)

The static map is now a graph. `parse.rs` parses each file with tree-sitter (18 grammars: Rust,
Python, JavaScript, TypeScript, TSX, PHP, Go, Java, Kotlin, Scala, C#, C, C++, Ruby, Swift,
Elixir, Lua, Bash) using each grammar's `tags.scm`, plus our own queries for Kotlin, Scala and
Bash and one extra Rust pattern for `Type::f()`. Imports are a regex per language. Other files
(Vue, Svelte, Dart, …) keep the regex scanner and the name-mention fallback.

- **Imports** resolve to files: relative paths (JS/TS with extensions and `index`, C/C++, Ruby,
  Bash), modules (Python `a.b`, Lua), Rust `mod`/`use crate::`/`super::`/another workspace crate,
  Go package folders, Java/Kotlin/Scala packages, C# namespaces, PHP namespaces (PSR-4 by
  namespace, then path), Elixir `defmodule`.
- **Calls** resolve by name: a definition in the same file; else in an imported file, or one a
  barrel it imports (`lib.rs`, `mod.rs`, `__init__.py`, `index.ts`) imports; else the only one in the
  repository (same language family). 2–5 candidates give edges marked ambiguous; more give none.
  A call on a value (`x.f()`, a macro) with a name under five characters never goes through a
  barrel, and one without a distinctive name (compound, ≥ 6 chars) never goes repository-wide;
  universal names (`default`, `new`, `from`, …) stop at direct imports.
- **Fan-in** = other non-test files that import the file or call into it (sure edges). **Tested** =
  a test file imports it or calls into it (or Rust inline tests); per function: a test calls it.
- **Auto-update**: each request (at most every 2 s) starts a background refresh: list the files,
  stat them, re-parse only the changed ones, rebuild the graph (cheap, in memory), save. Churn is
  re-read only when HEAD moves or after 10 minutes. The index is saved as JSON per checkout in
  `~/.glint/index/` and loaded when glintd starts, marked `stale` until the first refresh.
- **Surfaces**: `GET /v1/graph` (file or symbol), `GET /v1/graph/failure` (the callers of the function a failure came from, in the PostToolUse report and `glint_last_error`; `glint-index::at`), MCP `glint_callers {symbol?, file?, depth?}`;
  the code map opens a file in place with Imports, Imported by and its functions, each with
  "Called by" and "Calls" links (failing functions in red, ambiguous ones with "?", "called by N
  functions that failed").

Build cost (release `glintd`, macOS arm64, clean `target/`, same machine):

| glintd | size | clean build |
|---|---|---|
| before tree-sitter (`main` + fragile map) | 10.9 MiB | 39 s |
| all 18 grammars (default) | 42.9 MiB | 73 s |
| `--no-default-features` (without C#, Swift, Scala, Kotlin, Elixir) | 25.2 MiB | — |

Per grammar (static library): C# 5.1 MiB, Swift 4.0, Scala 3.9, Kotlin 3.3, C++ 3.3, TypeScript
+ TSX 2.8, Ruby 2.0, PHP 2.0, Elixir 1.4, Bash 1.3, Rust 1.1, C 0.6, Python, JavaScript, Java 0.4
each, Go 0.2, Lua 0.1. The five biggest of the less common ones are cargo features
(`extra-languages`, on by default: the ask was every language); a packager who wants a smaller
glintd builds with `--no-default-features`, and those files fall back to the regex scanner.

## Left to the builder / later

- graphify / codebase-memory fan-in when their index exists.
- Function-level churn (`git log -L`), ownership, complexity metrics.
- History of scores ("got worse this week").
