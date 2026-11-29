# Agent hooks for Codex, Gemini CLI, Cursor and GitHub Copilot

Status: Codex, Gemini CLI and Cursor implemented in 0.2.6; GitHub Copilot added after 0.2.9 (`glint hook --agent <claude|codex|gemini|cursor|copilot>`). Windsurf Cascade is not built (see below).

## Why

The benchmarks (docs/benchmarks/mcp.md) showed that the failure report a hook puts in front
of the agent right after a shell command is what makes it use runtime evidence. The MCP tools
alone were rarely called. Until 0.2.5 only Claude Code got those hooks. Codex CLI, Gemini CLI
and Cursor all have a hook system now, close enough to Claude Code's that one adapter layer can
serve them all.

## What each agent offers

Researched 2026-11-29 from the official docs and, where the docs were silent, the agent's
source. Each fact below names its page.

Sources:

- Codex: https://developers.openai.com/codex/hooks (the `.md` version of the same page), and
  `codex-rs/core/src/tools/context.rs` in https://github.com/openai/codex for the shape of
  `tool_response`.
- Gemini CLI: https://geminicli.com/docs/hooks/ ,
  https://github.com/google-gemini/gemini-cli/blob/main/docs/hooks/reference.md ,
  https://github.com/google-gemini/gemini-cli/blob/main/docs/tools/shell.md and
  `packages/core/src/tools/shell.ts` for the shell tool's output.
- Cursor: https://cursor.com/docs/agent/hooks (same text as https://cursor.com/docs/hooks.md)
  and https://cursor.com/docs/reference/third-party-hooks.md .

### Codex CLI

- Config: `~/.codex/hooks.json` (user, `$CODEX_HOME/hooks.json`), `.codex/hooks.json` in a
  trusted project, or inline `[hooks]` in `config.toml`. Same JSON shape as Claude Code:
  `{"hooks": {"PostToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "…", "timeout": 30}]}]}}`.
- On by default (feature key `hooks`; `codex_hooks` is the old alias).
- Trust: Codex runs a non managed hook only after the user reviewed and trusted its exact
  definition in `/hooks`. A new or changed hook is skipped until then, and Codex prints a
  warning at startup. Glint cannot trust it for the user; `glint install` says so.
- Events: `SessionStart`, `SessionEnd`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest`,
  `PostToolUse`, `PreCompact`, `PostCompact`, `SubagentStart`, `SubagentStop`, `Stop`,
  `Interrupt` and model request events.
- Payload: `session_id`, `transcript_path`, `cwd`, `hook_event_name`, `model`, plus
  `turn_id`, `tool_name`, `tool_use_id`, `tool_input`, `tool_response` on tool events.
  The shell tool is `Bash` (`tool_input.command`). File edits are `apply_patch` with the patch
  text in `tool_input.command`. There is no read tool: Codex reads files with shell commands.
- `tool_response` for `Bash` is the model facing output as one string, with no exit code
  (`ExecCommandToolOutput::post_tool_use_response`). PostToolUse also fires after a non zero
  exit.
- Context: `hookSpecificOutput.additionalContext` on SessionStart, UserPromptSubmit and
  PostToolUse becomes developer context (default cap 2500 tokens). Plain stdout counts only for
  SessionStart and UserPromptSubmit.
- Stop: `{"decision": "block", "reason": "…"}` continues the turn with `reason` as a new
  prompt; the next Stop has `stop_hook_active: true`.
- Timeout in seconds, default 600. Matchers are regexes on the tool name.
- Process identification: the hooks page documents no `CODEX_*` variable for hook commands.
  Codex's MCP client names itself `codex-mcp-client`.

### Gemini CLI

- Config: `hooks` in `~/.gemini/settings.json` (user) or `.gemini/settings.json` (project).
  Groups like Claude Code's: `{"matcher": "run_shell_command", "hooks": [{"type": "command", "command": "…", "name": "…", "timeout": 5000}]}`.
- Timeout in milliseconds, default 60000. Matchers: regex for tool events, exact string for
  lifecycle events. `/hooks enable-all`, `/hooks disable <name>` toggle them.
- Events: `SessionStart`, `SessionEnd`, `BeforeAgent`, `AfterAgent`, `BeforeModel`,
  `AfterModel`, `BeforeToolSelection`, `BeforeTool`, `AfterTool`, `PreCompress`,
  `Notification`.
- Payload: `session_id`, `transcript_path`, `cwd`, `hook_event_name`, `timestamp`. Tool events
  add `tool_name`, `tool_input`, and on AfterTool `tool_response` with `llmContent`,
  `returnDisplay` and an optional `error`. There is no tool call id.
- Tools: `run_shell_command` (`tool_input.command`), `read_file`, `write_file`, `replace`
  (`tool_input.file_path`). The shell tool's `llmContent` is `Output: …`, then `Error: …` and
  `Exit Code: N` lines when they apply.
- Context: stdout must be JSON only. `hookSpecificOutput.additionalContext` works on
  SessionStart (first turn of history), BeforeAgent (appended to this turn's prompt) and
  AfterTool (appended to the tool result).
- Turn end: `AfterAgent` with `{"decision": "deny", "reason": "…"}` rejects the answer and
  sends `reason` as a new prompt; the retry carries `stop_hook_active: true`.
- Environment for hooks: `GEMINI_PROJECT_DIR`, `GEMINI_SESSION_ID`, `GEMINI_CWD`,
  `CLAUDE_PROJECT_DIR` (alias). Shell commands the agent runs get `GEMINI_CLI=1`. The MCP
  client names itself `gemini-cli-mcp-client`.

### Cursor

- Config: `~/.cursor/hooks.json` (user) or `.cursor/hooks.json` (project):
  `{"version": 1, "hooks": {"postToolUse": [{"command": "…", "timeout": 5, "matcher": "Shell"}]}}`.
  Entries are flat (no group with a nested `hooks` list). Timeout in seconds.
- Events used here: `sessionStart`, `beforeSubmitPrompt`, `preToolUse`, `postToolUse`,
  `postToolUseFailure`, `stop`, `sessionEnd`. Also `beforeShellExecution`,
  `afterShellExecution`, `beforeReadFile`, `afterFileEdit` and others.
- Payload: every hook has `conversation_id`, `generation_id`, `hook_event_name`,
  `cursor_version`, `workspace_roots`, `transcript_path`. Tool hooks add `tool_name` (`Shell`,
  `Read`, `Write`, `Grep`, `Delete`, `Task`, `MCP:<name>`), `tool_input`, `tool_use_id`, `cwd`;
  `postToolUse` has `tool_output`, a JSON string like `{"exitCode":0,"stdout":"…"}`;
  `postToolUseFailure` has `error_message`, `failure_type`, `is_interrupt`. `stop` has
  `status` and `loop_count`. `sessionStart` has `session_id` (the conversation id).
- Context: `additional_context` in the reply of `sessionStart` (initial system context),
  `postToolUse` and `postToolUseFailure` (after the tool result). `beforeSubmitPrompt` cannot
  add context.
- Stop: `{"followup_message": "…"}` is sent as the next user message. `loop_count` counts
  earlier follow ups; Cursor caps them at `loop_limit` (5 by default).
- Environment for hooks: `CURSOR_PROJECT_DIR`, `CURSOR_VERSION`, `CLAUDE_PROJECT_DIR`. The
  editor's bundle id is `com.todesktop.230313mzl4w4u92` (already known to
  `glint_core::detect`).
- Claude Code compatibility: Cursor also runs the hooks in `~/.claude/settings.json` and
  `.claude/settings.json` when "Include Third-Party Plugins, Skills, and Other Configs" is on,
  which is the default. It maps the event names and accepts Claude Code's reply shapes
  (`decision: block` on Stop becomes a follow up). So a Mac with Claude Code and Cursor already
  ran Glint's Claude Code hooks inside Cursor, with Cursor's payloads.
- The docs do not say whether the `cursor-agent` CLI reads the same `hooks.json`.

## Design

One command, one internal shape. `glint hook --agent <agent>` reads the agent's stdin JSON and
turns it into the Claude Code payload that hook.rs has always handled (`hook_event_name`,
`session_id`, `cwd`, `tool_name`, `tool_input`, `tool_use_id`, `tool_response`, `error`,
`stop_hook_active`). Everything after that is unchanged: the marks per session, the budgets
(5 failures listed, about 400 bytes per report), once per session rules (blind spot, file
lines, new failures inside passing tests), the Stop guard that blocks once, and silence when
nothing failed. The reply hook.rs builds (Claude Code's `hookSpecificOutput.additionalContext`
or `decision: block`) is then rendered in the agent's own format.

```
agent stdin ──normalize(agent)──▶ Claude Code shape ──▶ glintd /v1/hooks/<agent>
                                          │
                                          ▼
                                  hook.rs context()  ──render(agent)──▶ agent stdout
```

The adapter lives in `crates/glint-cli/src/hook/adapt.rs`, pure functions with fixture tests
taken from the docs' examples.

glintd decodes every agent's hooks with the Claude Code decoder (they arrive in that shape) at
`/v1/hooks/codex`, `/v1/hooks/gemini-cli` and `/v1/hooks/cursor`. Events are named after the
agent: `origin.framework` and the run `<agent>:<session>`, so the timeline says "Codex session"
and the Agents view counts each agent apart.

### Event mapping

| Glint (Claude Code) | Codex | Gemini CLI | Cursor |
|---|---|---|---|
| SessionStart | SessionStart | SessionStart | sessionStart |
| UserPromptSubmit | UserPromptSubmit | BeforeAgent | beforeSubmitPrompt (no reply) |
| PreToolUse | PreToolUse | BeforeTool | preToolUse |
| PostToolUse | PostToolUse | AfterTool | postToolUse |
| PostToolUseFailure | PostToolUse (no separate event) | AfterTool with `error` | postToolUseFailure |
| Stop | Stop | AfterAgent | stop |
| SessionEnd | SessionEnd | SessionEnd | sessionEnd |

GitHub Copilot uses Claude Code's PascalCase names and payload (VS Code shape), so it has no
column of its own: its events are the first column.

### Tool mapping

| Glint | Codex | Gemini CLI | Cursor |
|---|---|---|---|
| Bash | Bash | run_shell_command | Shell |
| Read | (none: reads go through Bash) | read_file | Read |
| Edit | apply_patch (first file in the patch) | replace | Write |
| Write | apply_patch (`*** Add File`) | write_file | Write |

Copilot: `run_in_terminal` and `bash` are Bash; `replace_string_in_file`, `edit_file` and `edit` are
Edit; `create_file` and `create` are Write; `read_file` and `view` are Read.

### Replies

| Glint reply | Codex | Gemini CLI | Cursor |
|---|---|---|---|
| additionalContext at session start | same JSON | `hookSpecificOutput.additionalContext` | `additional_context` |
| additionalContext on a prompt | same JSON | same, `hookEventName: BeforeAgent` | not possible: nothing printed |
| additionalContext after a tool | same JSON | same, `hookEventName: AfterTool` | `additional_context` |
| Stop `decision: block` | same JSON | `decision: deny` on AfterAgent | `followup_message` |

### GitHub Copilot (VS Code agent mode and the Copilot CLI)

Researched 2026-11-29. Copilot has a hook system that can add context to the model. Two docs
describe it, and they agree where they overlap:

- VS Code: https://code.visualstudio.com/docs/agent-customization/hooks.md (Configure agent hooks),
  and the legacy reference https://code.visualstudio.com/docs/agents/reference/hooks-reference
  (that harness is deprecated and removed in February 2027; the hook shapes are the same).
- Copilot CLI and the Copilot harness: https://docs.github.com/en/copilot/reference/hooks-reference
  (the quick reference), with https://docs.github.com/en/copilot/concepts/customizations/hooks
  as the overview.

- Config: `~/.copilot/hooks/*.json` (user; `$COPILOT_HOME/hooks/` when set), `.github/hooks/*.json`
  (repository), and inline `hooks` maps in `~/.copilot/settings.json` and in the repository's
  `.github/copilot/settings.json`. The file format is `{"version": 1, "hooks": {...}}`. The
  harness also reads `.claude/settings.json`. Glint's entries go in `~/.copilot/hooks/hooks.json`, merged with the user's own hooks there.
- Events: config keys are camelCase in the CLI (`sessionStart`, `userPromptSubmitted`,
  `preToolUse`, `postToolUse`, `postToolUseFailure`, `agentStop`, `subagentStart`, `subagentStop`,
  `errorOccurred`, `preCompact`, `sessionEnd`, and CLI-only `notification` and
  `permissionRequest`). PascalCase names (`PreToolUse`, `PostToolUse`, `SessionStart`,
  `UserPromptSubmit`, `Stop`, `SubagentStart`, `SubagentStop`, `PreCompact`) get the VS Code
  payload with snake_case fields. Glint uses the PascalCase names: a hook entry named `Stop`
  receives the same `hook_event_name` and snake_case fields as Claude Code's.
- Stdin (VS Code shape): `session_id`, `hook_event_name`, `cwd`, `transcript_path`, `timestamp`;
  `SessionStart` adds `source`; tool events add `tool_name`, `tool_input`, `tool_use_id`,
  `tool_response` (a string or an object). The CLI's own camelCase shape (`sessionId`, `toolName`,
  `toolArgs`, `toolResult.textResultForLlm`) is not used: Glint never registers camelCase keys.
- Context: `hookSpecificOutput.additionalContext` on SessionStart and PostToolUse (VS Code). The CLI
  reads a top-level `additionalContext` on sessionStart and postToolUse (capped at 10 KB). The
  adapter writes both, so each host reads the one it knows. Stop: `{"decision": "block", "reason": ...}`
  on `Stop` (VS Code) and `agentStop` (CLI).
- Exit codes: 0 means stdout is parsed. 2 is a warning (and for PostToolUse, stdout is appended as
  context); other non-zero codes are logged and the run goes on. A non-zero exit from `preToolUse`
  denies the tool.
- Timeout: `timeoutSec` in seconds, default 30 (`timeout` is an alias used when `timeoutSec` is
  absent). A timeout does not stop the agent.
- Trust: repository hooks need a trusted folder, and hooks in a custom agent run only while that
  agent is selected. The docs describe no approval step for user hooks. `disableAllHooks` and the
  VS Code `chat.useHooks` setting turn hooks off; Glint does not change either. Enterprise policy can
  block user hooks (`allowManagedHooksOnly`).
- Process identification: no `COPILOT_*` variable is documented for hook commands. The MCP server is
  registered in VS Code's `mcp.json`, so the Copilot hooks follow VS Code's MCP entry (see install).

Copilot's tools have their own names. `run_in_terminal` and `bash` are the shell tool (`command`
input, output as one string, no exit code, like Codex); `replace_string_in_file`, `edit_file` and
`edit` are edits, `create_file` and `create` are new files, `read_file` and `view` are reads. The
adapter maps them to Claude Code's names, and the file path is `filePath` (or `path`).

### Windsurf Cascade: not built

Researched 2026-11-29. The Windsurf docs moved. https://docs.windsurf.com/windsurf/cascade/hooks
redirects to https://docs.devin.ai/desktop/cascade/hooks, and that page gives only `.devin/hooks.v1.json`
(project, or user level), the `PreToolUse` example and the note that hooks do not run in Restricted
Mode. It lists no event names, stdin fields, exit code meanings or stdout fields. The Devin CLI
reference (https://docs.devin.ai/cli/extensibility/hooks/overview.md) does document
`PostToolUse.hookSpecificOutput.additionalContext`, but it does not say that Windsurf Cascade reads
its files. Third-party write-ups name Cascade events such as `pre_run_command` and `post_write_code`,
where only pre hooks can block, and they say nothing about a post hook feeding the model. Nothing we
could read confirms a context channel for Cascade, so Glint does not build it. A Windsurf adapter needs
the official Cascade hook reference, checked on a machine that runs Windsurf.

### Gaps and what we do instead

- Codex `Bash` output has no exit code. Glint scans the output as it does for Claude Code:
  failing tests and assertion errors count as a failed command; an error line with an unknown
  exit code does not. So the blind spot hint fires on failing tests only, and a passing test
  command is recognized by its output, not by exit code 0.
- Codex has no read event: the file line ("this file failed 3 times …") comes only when Codex
  edits a file. Codex hooks also need the user's one time trust in `/hooks`.
- Gemini has no tool call id. The adapter derives one from the session, the tool name and its
  input, which are the same in BeforeTool and AfterTool, so a test run still has a start.
- Cursor cannot add context when the user submits a prompt. The "new failures since the last
  prompt" line is skipped; the prompt still marks the turn for the Stop guard, and the
  postToolUse report and Stop follow up still work.
- Cursor already runs Claude Code's hooks. When `~/.cursor/hooks.json` has Glint's hook, a
  Claude Code hook invocation that carries a Cursor payload (`cursor_version`) exits at once,
  so each event is handled once. Without Glint in `hooks.json`, such a payload is handled as
  Cursor's.
- Cursor's stop follow up limit is 5 by default; Glint asks for one at most per turn anyway.

### Install, uninstall, doctor

`glint install` (the agents step) adds Glint's hooks for each agent it finds, next to the MCP
server it already adds:

- Codex: `~/.codex/hooks.json`, groups with `"command": "'<bin>' hook --agent codex"`,
  timeout 5 (seconds). Then a line: open `/hooks` in Codex and trust Glint's hooks.
- Gemini CLI: `hooks` in `~/.gemini/settings.json`, `"name": "glint"`, timeout 5000 (ms).
- Cursor: `~/.cursor/hooks.json`, flat entries, timeout 5 (seconds), `"version": 1` when the
  file is new.
- GitHub Copilot: `~/.copilot/hooks/hooks.json`, Claude Code's groups under PascalCase names,
  timeout 5 (seconds), `"version": 1` added to the file. It is installed when `~/.copilot` or VS Code
  is found. Its refresh after an update follows VS Code's MCP entry: Glint's hooks go to Copilot
  only where Glint's MCP server is in VS Code's `mcp.json`. The docs describe no approval step for user
  hooks, so Glint's do not wait for one.

Same rules as for Claude Code: the user's hooks and key order are kept, Glint's entry is
updated in place when it is already there, a file that is not plain JSON is left alone with a
hint, a timestamped backup is kept before each change, files are replaced in one step, and a
second install changes nothing. `glint uninstall` removes only Glint's entries (and drops
event lists it emptied). `glint doctor` reports hooks per agent.

### Agent identification

Each hook records what it told the agent under the agent's id (`codex`, `gemini-cli`,
`cursor`, `copilot`), the names the Agents view and `glint stats` already know from MCP clients. The
session start event carries the host app (terminal or editor bundle id) for every agent, as it
did for Claude Code.
