//! Other agents' hooks in Claude Code's shape, and Glint's replies in theirs
//! (docs/design/agent-hooks.md).
//!
//! `normalize` turns a Codex, Gemini CLI, Cursor or GitHub Copilot hook payload into the Claude
//! Code payload the rest of `glint hook` handles (`hook_event_name`, `session_id`, `cwd`,
//! `tool_name`, `tool_input`, `tool_use_id`, `tool_response`, `error`, `stop_hook_active`);
//! `render` turns the Claude Code reply (`hookSpecificOutput.additionalContext`, or
//! `decision: block` on Stop) into what the agent reads. Pure functions: no I/O.

use serde_json::{Map, Value, json};

/// The agents `glint hook --agent` speaks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Gemini,
    Cursor,
    Copilot,
}

impl Agent {
    /// From the `--agent` value: the short name or the id.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude" | "claude-code" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "gemini" | "gemini-cli" => Some(Self::Gemini),
            "cursor" => Some(Self::Cursor),
            "copilot" => Some(Self::Copilot),
            _ => None,
        }
    }

    /// The id glintd, `glint stats` and the Agents view know it by.
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude-code",
            Self::Codex => "codex",
            Self::Gemini => "gemini-cli",
            Self::Cursor => "cursor",
            Self::Copilot => "copilot",
        }
    }

    /// The name `--agent` takes in an installed hook command.
    pub fn flag(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
            Self::Cursor => "cursor",
            Self::Copilot => "copilot",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Gemini => "Gemini CLI",
            Self::Cursor => "Cursor",
            Self::Copilot => "GitHub Copilot",
        }
    }
}

/// Whether a payload came from Cursor (it runs Claude Code's hooks too, with its own payloads).
pub fn from_cursor(raw: &Value) -> bool {
    raw.get("cursor_version").is_some() || (raw.get("conversation_id").is_some() && raw.get("generation_id").is_some())
}

/// The agent's payload in Claude Code's shape; `None` for an event Glint has no use for.
pub fn normalize(agent: Agent, raw: &Value) -> Option<Value> {
    match agent {
        Agent::Claude => Some(raw.clone()),
        Agent::Codex => Some(codex(raw)),
        Agent::Gemini => gemini(raw),
        Agent::Cursor => cursor(raw),
        Agent::Copilot => copilot(raw),
    }
}

/// Claude Code's reply (`reply`, the JSON hook.rs printed for the normalized event `event`)
/// in the agent's format, for its original event `raw_event`. `None`: print nothing.
pub fn render(agent: Agent, raw_event: &str, reply: &str) -> Option<String> {
    if agent == Agent::Claude || agent == Agent::Codex {
        // Codex reads Claude Code's shapes as they are: additionalContext on SessionStart,
        // UserPromptSubmit and PostToolUse; decision/reason on Stop.
        return Some(reply.to_owned());
    }
    let v: Value = serde_json::from_str(reply).ok()?;
    let context = v.pointer("/hookSpecificOutput/additionalContext").and_then(Value::as_str);
    let block = (v["decision"] == "block").then(|| v["reason"].as_str()).flatten();
    let out = match agent {
        Agent::Gemini => match (context, block) {
            (Some(c), _) => json!({ "hookSpecificOutput": { "hookEventName": raw_event, "additionalContext": c } }),
            // AfterAgent: reject the answer once, with the reason as the next prompt.
            (None, Some(r)) => json!({ "decision": "deny", "reason": r }),
            _ => return None,
        },
        Agent::Cursor => match (context, block) {
            // beforeSubmitPrompt takes no context: say nothing rather than something it ignores.
            (Some(_), _) if lower(raw_event) == "beforesubmitprompt" => return None,
            (Some(c), _) => json!({ "additional_context": c }),
            (None, Some(r)) => json!({ "followup_message": r }),
            _ => return None,
        },
        // Both reply shapes: VS Code reads hookSpecificOutput, the Copilot CLI the top level.
        Agent::Copilot => match (context, block) {
            (Some(c), _) => json!({ "hookSpecificOutput": { "hookEventName": raw_event, "additionalContext": c }, "additionalContext": c }),
            (None, Some(r)) => json!({ "decision": "block", "reason": r }),
            _ => return None,
        },
        Agent::Claude | Agent::Codex => unreachable!(),
    };
    Some(out.to_string())
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty())
}

/// Copies the fields every event has.
fn common(raw: &Value, event: &str, session: Option<&str>, cwd: Option<&str>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("hook_event_name".into(), json!(event));
    if let Some(x) = session {
        m.insert("session_id".into(), json!(x));
    }
    if let Some(x) = cwd {
        m.insert("cwd".into(), json!(x));
    }
    for k in ["transcript_path", "model", "source", "reason", "prompt"] {
        if let Some(v) = raw.get(k).filter(|v| !v.is_null()) {
            m.insert(k.into(), v.clone());
        }
    }
    m
}

// ---------------------------------------------------------------------------------- Codex

/// Codex speaks Claude Code's events and fields; only its tools differ. `Bash` output is one
/// string with no exit code; file edits are `apply_patch` with the patch in `command`.
fn codex(raw: &Value) -> Value {
    let mut v = raw.clone();
    if v["tool_name"] == "Bash"
        && let Some(out) = v.get("tool_response").and_then(Value::as_str).map(str::to_owned)
    {
        v["tool_response"] = json!({ "stdout": out, "stderr": "" });
    }
    if v["tool_name"] == "apply_patch"
        && let Some(patch) = v["tool_input"]["command"].as_str()
        && let Some((tool, file)) = patch_file(patch)
    {
        // Patches name files relative to the session's folder; the file line wants a path.
        let file = match s(raw, "cwd") {
            Some(cwd) if !file.starts_with('/') => format!("{}/{file}", cwd.trim_end_matches('/')),
            _ => file,
        };
        v["tool_name"] = json!(tool);
        v["tool_input"] = json!({ "file_path": file });
    }
    v
}

/// The first file an `apply_patch` patch touches: `Edit` for an update, `Write` for a new file.
fn patch_file(patch: &str) -> Option<(&'static str, String)> {
    patch.lines().find_map(|l| {
        let l = l.trim();
        if let Some(f) = l.strip_prefix("*** Update File:") {
            Some(("Edit", f.trim().to_owned()))
        } else {
            l.strip_prefix("*** Add File:").map(|f| ("Write", f.trim().to_owned()))
        }
    })
}

// ---------------------------------------------------------------------------------- Gemini

fn gemini_tool(name: &str) -> &str {
    match name {
        "run_shell_command" => "Bash",
        "read_file" => "Read",
        "write_file" => "Write",
        "replace" => "Edit",
        other => other,
    }
}

/// Gemini CLI: BeforeAgent is the prompt, AfterAgent the turn's end, BeforeTool/AfterTool the
/// tool hooks (no call id: one is derived from the session, tool and input, the same before
/// and after).
fn gemini(raw: &Value) -> Option<Value> {
    let event = match s(raw, "hook_event_name")? {
        "SessionStart" => "SessionStart",
        "SessionEnd" => "SessionEnd",
        "BeforeAgent" => "UserPromptSubmit",
        "AfterAgent" => "Stop",
        "BeforeTool" => "PreToolUse",
        "AfterTool" => "PostToolUse",
        "Notification" => "Notification",
        "PreCompress" => "PreCompact",
        _ => return None,
    };
    let session = s(raw, "session_id");
    let mut m = common(raw, event, session, s(raw, "cwd"));
    if event == "Stop" {
        m.insert("stop_hook_active".into(), json!(raw["stop_hook_active"] == true));
        if let Some(r) = s(raw, "prompt_response") {
            m.insert("last_assistant_message".into(), json!(r));
        }
    }
    if let Some(msg) = s(raw, "message") {
        m.insert("message".into(), json!(msg));
    }
    if let Some(name) = s(raw, "tool_name") {
        let input = raw.get("tool_input").cloned().unwrap_or(Value::Null);
        let mut input_n = input.clone();
        // Older Gemini CLI versions call the path `absolute_path`.
        if input_n.get("file_path").is_none()
            && let Some(p) = input.get("absolute_path").or_else(|| input.get("path")).cloned()
        {
            input_n["file_path"] = p;
        }
        m.insert("tool_name".into(), json!(gemini_tool(name)));
        m.insert("tool_use_id".into(), json!(derived_id(session.unwrap_or(""), name, &input)));
        m.insert("tool_input".into(), input_n);
        if event == "PostToolUse" {
            let r = &raw["tool_response"];
            let text = r["llmContent"].as_str().map(str::to_owned).or_else(|| r["returnDisplay"].as_str().map(str::to_owned)).unwrap_or_default();
            let mut resp = json!({ "stdout": text, "stderr": "" });
            if let Some(code) = exit_code(&text) {
                resp["exit_code"] = json!(code);
            }
            m.insert("tool_response".into(), resp);
            let error = match &r["error"] {
                Value::Null => None,
                Value::String(e) if e.is_empty() => None,
                Value::Object(o) => o.get("message").cloned().or_else(|| Some(r["error"].clone())),
                e => Some(e.clone()),
            };
            if let Some(e) = error {
                m.insert("hook_event_name".into(), json!("PostToolUseFailure"));
                m.insert("error".into(), e);
            }
        }
    }
    Some(Value::Object(m))
}

/// `Exit Code: N` in a Gemini shell result.
fn exit_code(text: &str) -> Option<i64> {
    text.lines().rev().find_map(|l| l.trim().strip_prefix("Exit Code:").and_then(|c| c.trim().parse().ok()))
}

/// A stable id for a tool call that has none: FNV-1a of session, tool and input.
fn derived_id(session: &str, tool: &str, input: &Value) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in session.bytes().chain([0]).chain(tool.bytes()).chain([0]).chain(input.to_string().into_bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("g{h:016x}")
}

// ---------------------------------------------------------------------------------- Copilot

fn copilot_tool(name: &str) -> &str {
    match name {
        "bash" | "run_in_terminal" => "Bash",
        "view" | "read_file" => "Read",
        "edit" | "replace_string_in_file" | "multi_replace_string_in_file" | "edit_file" => "Edit",
        "create" | "create_file" => "Write",
        other => other,
    }
}

/// GitHub Copilot (VS Code agent mode and the Copilot CLI). Glint registers its hooks under
/// PascalCase names, which both hosts send in the VS Code-compatible shape: snake_case fields
/// and `hook_event_name` (docs/design/agent-hooks.md). Its tools have their own names, and a
/// shell result is one string, like Codex's.
fn copilot(raw: &Value) -> Option<Value> {
    let event = s(raw, "hook_event_name")?;
    if !matches!(event, "SessionStart" | "UserPromptSubmit" | "PreToolUse" | "PostToolUse" | "Stop") {
        return None;
    }
    let mut v = raw.clone();
    if let Some(name) = s(raw, "tool_name") {
        let tool = copilot_tool(name);
        v["tool_name"] = json!(tool);
        if tool == "Bash"
            && let Some(out) = raw.get("tool_response").and_then(Value::as_str)
        {
            v["tool_response"] = json!({ "stdout": out, "stderr": "" });
        }
        // Copilot's file tools name the path `filePath` (or `path`); the file line wants `file_path`.
        let mut input = raw.get("tool_input").cloned().unwrap_or(Value::Null);
        if input.get("file_path").is_none()
            && let Some(p) = ["filePath", "path"].iter().find_map(|k| input.get(*k).cloned())
        {
            input["file_path"] = p;
        }
        v["tool_input"] = input;
    }
    Some(v)
}

// ---------------------------------------------------------------------------------- Cursor

fn cursor_tool(name: &str) -> &str {
    match name {
        "Shell" => "Bash",
        "Write" | "Edit" | "StrReplace" | "MultiEdit" => "Edit",
        other => other,
    }
}

/// Cursor: camelCase events, the conversation id as the session, `tool_output` as a JSON
/// string. Also takes the Claude Code event names Cursor may use when it runs Claude Code's
/// hooks.
fn cursor(raw: &Value) -> Option<Value> {
    let event = match lower(s(raw, "hook_event_name")?).as_str() {
        "sessionstart" => "SessionStart",
        "sessionend" => "SessionEnd",
        "beforesubmitprompt" | "userpromptsubmit" => "UserPromptSubmit",
        "pretooluse" => "PreToolUse",
        "posttooluse" => "PostToolUse",
        "posttoolusefailure" => "PostToolUseFailure",
        "stop" => "Stop",
        "precompact" => "PreCompact",
        _ => return None,
    };
    let session = s(raw, "conversation_id").or_else(|| s(raw, "session_id"));
    let roots = raw["workspace_roots"].as_array().and_then(|r| r.first()).and_then(Value::as_str);
    let cwd = s(raw, "cwd").or(roots).map(str::to_owned).or_else(|| std::env::var("CURSOR_PROJECT_DIR").ok());
    let mut m = common(raw, event, session, cwd.as_deref());
    if event == "Stop" {
        m.insert("stop_hook_active".into(), json!(raw["loop_count"].as_u64().is_some_and(|n| n > 0)));
    }
    if let Some(name) = s(raw, "tool_name") {
        let mut input = raw.get("tool_input").cloned().unwrap_or(Value::Null);
        if input.get("file_path").is_none()
            && let Some(p) = ["path", "target_file", "filePath"].iter().find_map(|k| input.get(*k).cloned())
        {
            input["file_path"] = p;
        }
        m.insert("tool_name".into(), json!(cursor_tool(name)));
        m.insert("tool_input".into(), input);
        if let Some(id) = s(raw, "tool_use_id") {
            m.insert("tool_use_id".into(), json!(id));
        }
        if event == "PostToolUse" {
            m.insert("tool_response".into(), cursor_output(raw.get("tool_output")));
        }
        if event == "PostToolUseFailure" {
            m.insert("error".into(), json!(s(raw, "error_message").unwrap_or("failed")));
            m.insert("tool_response".into(), json!({ "interrupted": raw["is_interrupt"] == true }));
        }
    }
    Some(Value::Object(m))
}

/// Cursor's `tool_output`: a JSON string (`{"exitCode":0,"stdout":"…"}`), or plain text.
fn cursor_output(out: Option<&Value>) -> Value {
    let parsed = match out {
        Some(Value::String(t)) => serde_json::from_str::<Value>(t).unwrap_or_else(|_| json!({ "stdout": t })),
        Some(v) => v.clone(),
        None => Value::Null,
    };
    let text = |k: &[&str]| k.iter().find_map(|k| parsed.get(*k).and_then(Value::as_str)).unwrap_or("").to_owned();
    let mut r = json!({ "stdout": text(&["stdout", "output"]), "stderr": text(&["stderr"]) });
    if let Some(c) = ["exitCode", "exit_code"].iter().find_map(|k| parsed.get(*k).and_then(Value::as_i64)) {
        r["exit_code"] = json!(c);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = format!("{}/src/fixtures/agent-hooks/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))).unwrap()
    }

    #[test]
    fn codex_bash_output_becomes_stdout_and_patches_name_their_file() {
        let n = normalize(Agent::Codex, &fixture("codex-post-bash")).unwrap();
        assert_eq!((n["hook_event_name"].as_str(), n["tool_name"].as_str()), (Some("PostToolUse"), Some("Bash")));
        assert_eq!(n["tool_input"]["command"], "pytest -q");
        assert!(n["tool_response"]["stdout"].as_str().unwrap().contains("1 failed"));
        assert_eq!((n["session_id"].as_str(), n["cwd"].as_str(), n["tool_use_id"].as_str()), (Some("thr_123"), Some("/workspace/shop"), Some("call_9")));

        let p = normalize(Agent::Codex, &fixture("codex-post-patch")).unwrap();
        assert_eq!((p["tool_name"].as_str(), p["tool_input"]["file_path"].as_str()), (Some("Edit"), Some("/workspace/shop/app/cart.py")));
        let stop = normalize(Agent::Codex, &fixture("codex-stop")).unwrap();
        assert_eq!((stop["hook_event_name"].as_str(), stop["stop_hook_active"].as_bool()), (Some("Stop"), Some(false)));
    }

    #[test]
    fn gemini_events_and_tools_map_to_claude_codes() {
        let pre = normalize(Agent::Gemini, &fixture("gemini-before-shell")).unwrap();
        let post = normalize(Agent::Gemini, &fixture("gemini-after-shell")).unwrap();
        assert_eq!((pre["hook_event_name"].as_str(), pre["tool_name"].as_str()), (Some("PreToolUse"), Some("Bash")));
        assert_eq!(post["tool_name"], "Bash");
        assert_eq!(pre["tool_use_id"], post["tool_use_id"], "one call, one id before and after");
        assert_eq!(post["tool_response"]["exit_code"], 1);
        assert_eq!(post["hook_event_name"], "PostToolUse");
        let failed = normalize(Agent::Gemini, &fixture("gemini-after-shell-error")).unwrap();
        assert_eq!(failed["hook_event_name"], "PostToolUseFailure");
        let read = normalize(Agent::Gemini, &fixture("gemini-after-read")).unwrap();
        assert_eq!((read["tool_name"].as_str(), read["tool_input"]["file_path"].as_str()), (Some("Read"), Some("/work/shop/app/cart.py")));
        let prompt = normalize(Agent::Gemini, &fixture("gemini-before-agent")).unwrap();
        assert_eq!((prompt["hook_event_name"].as_str(), prompt["prompt"].as_str()), (Some("UserPromptSubmit"), Some("fix the cart total")));
        let stop = normalize(Agent::Gemini, &fixture("gemini-after-agent")).unwrap();
        assert_eq!((stop["hook_event_name"].as_str(), stop["stop_hook_active"].as_bool()), (Some("Stop"), Some(false)));
        assert!(normalize(Agent::Gemini, &json!({"hook_event_name": "AfterModel", "session_id": "s"})).is_none());
    }

    #[test]
    fn cursor_events_tools_and_output_map_to_claude_codes() {
        let raw = fixture("cursor-post-shell");
        assert!(from_cursor(&raw));
        let n = normalize(Agent::Cursor, &raw).unwrap();
        assert_eq!((n["hook_event_name"].as_str(), n["tool_name"].as_str()), (Some("PostToolUse"), Some("Bash")));
        assert_eq!((n["session_id"].as_str(), n["cwd"].as_str()), (Some("c-42"), Some("/project")));
        assert_eq!(n["tool_response"]["exit_code"], 1);
        assert!(n["tool_response"]["stdout"].as_str().unwrap().contains("FAILED"));
        let start = normalize(Agent::Cursor, &fixture("cursor-session-start")).unwrap();
        assert_eq!((start["hook_event_name"].as_str(), start["session_id"].as_str(), start["cwd"].as_str()), (Some("SessionStart"), Some("c-42"), Some("/project")));
        let fail = normalize(Agent::Cursor, &fixture("cursor-post-failure")).unwrap();
        assert_eq!((fail["hook_event_name"].as_str(), fail["error"].as_str()), (Some("PostToolUseFailure"), Some("Command timed out after 30s")));
        let stop = normalize(Agent::Cursor, &fixture("cursor-stop")).unwrap();
        assert_eq!((stop["hook_event_name"].as_str(), stop["stop_hook_active"].as_bool()), (Some("Stop"), Some(false)));
        let again = normalize(Agent::Cursor, &json!({"hook_event_name": "stop", "conversation_id": "c", "generation_id": "g", "loop_count": 1})).unwrap();
        assert_eq!(again["stop_hook_active"], true);
        let read = normalize(Agent::Cursor, &json!({"hook_event_name": "postToolUse", "conversation_id": "c", "tool_name": "Read", "tool_input": {"path": "/p/a.py"}, "cwd": "/p"})).unwrap();
        assert_eq!((read["tool_name"].as_str(), read["tool_input"]["file_path"].as_str()), (Some("Read"), Some("/p/a.py")));
        assert!(!from_cursor(&fixture("codex-post-bash")));
    }

    #[test]
    fn copilot_events_and_tools_map_to_claude_codes() {
        let start = normalize(Agent::Copilot, &fixture("copilot-session-start")).unwrap();
        assert_eq!((start["hook_event_name"].as_str(), start["session_id"].as_str(), start["cwd"].as_str()), (Some("SessionStart"), Some("cp-7"), Some("/workspace/shop")));
        let bash = normalize(Agent::Copilot, &fixture("copilot-post-bash")).unwrap();
        assert_eq!((bash["tool_name"].as_str(), bash["tool_input"]["command"].as_str()), (Some("Bash"), Some("pytest -q")));
        assert!(bash["tool_response"]["stdout"].as_str().unwrap().contains("1 failed"));
        let edit = normalize(Agent::Copilot, &fixture("copilot-post-edit")).unwrap();
        assert_eq!((edit["tool_name"].as_str(), edit["tool_input"]["file_path"].as_str()), (Some("Edit"), Some("/workspace/shop/app/cart.py")));
        let stop = normalize(Agent::Copilot, &fixture("copilot-stop")).unwrap();
        assert_eq!((stop["hook_event_name"].as_str(), stop["stop_hook_active"].as_bool()), (Some("Stop"), Some(false)));
        assert!(normalize(Agent::Copilot, &json!({"hook_event_name": "SessionEnd", "session_id": "s"})).is_none());
        assert!(normalize(Agent::Copilot, &json!({"hook_event_name": "PreCompact", "session_id": "s"})).is_none());
        assert_eq!(Agent::parse("copilot").map(Agent::id), Some("copilot"));
    }

    #[test]
    fn replies_are_rendered_in_each_agents_format() {
        let ctx = |e: &str| json!({ "hookSpecificOutput": { "hookEventName": e, "additionalContext": "Glint: boom" } }).to_string();
        let stop = json!({ "decision": "block", "reason": "Before you finish: fix it" }).to_string();
        // Claude Code and Codex: as is.
        assert_eq!(render(Agent::Codex, "PostToolUse", &ctx("PostToolUse")).unwrap(), ctx("PostToolUse"));
        assert_eq!(render(Agent::Codex, "Stop", &stop).unwrap(), stop);
        // Gemini: its own event name; AfterAgent denies once.
        let g: Value = serde_json::from_str(&render(Agent::Gemini, "AfterTool", &ctx("PostToolUse")).unwrap()).unwrap();
        assert_eq!(g, json!({ "hookSpecificOutput": { "hookEventName": "AfterTool", "additionalContext": "Glint: boom" } }));
        let g: Value = serde_json::from_str(&render(Agent::Gemini, "AfterAgent", &stop).unwrap()).unwrap();
        assert_eq!(g, json!({ "decision": "deny", "reason": "Before you finish: fix it" }));
        // Cursor: flat fields; nothing on a prompt (it cannot take context there).
        let c: Value = serde_json::from_str(&render(Agent::Cursor, "postToolUse", &ctx("PostToolUse")).unwrap()).unwrap();
        assert_eq!(c, json!({ "additional_context": "Glint: boom" }));
        let c: Value = serde_json::from_str(&render(Agent::Cursor, "stop", &stop).unwrap()).unwrap();
        assert_eq!(c, json!({ "followup_message": "Before you finish: fix it" }));
        assert!(render(Agent::Cursor, "beforeSubmitPrompt", &ctx("UserPromptSubmit")).is_none());
        // Copilot: both context fields, and the Stop block as the Claude Code reply has it.
        let p: Value = serde_json::from_str(&render(Agent::Copilot, "PostToolUse", &ctx("PostToolUse")).unwrap()).unwrap();
        assert_eq!(p, json!({ "hookSpecificOutput": { "hookEventName": "PostToolUse", "additionalContext": "Glint: boom" }, "additionalContext": "Glint: boom" }));
        assert_eq!(render(Agent::Copilot, "Stop", &stop).unwrap(), stop);
        assert_eq!(Agent::parse("gemini").map(Agent::id), Some("gemini-cli"));
        assert_eq!(Agent::parse("claude").map(Agent::id), Some("claude-code"));
        assert!(Agent::parse("aider").is_none());
    }
}
