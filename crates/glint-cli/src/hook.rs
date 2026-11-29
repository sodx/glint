//! `glint hook`: the command a coding agent runs as a hook. Forwards the hook's stdin JSON to
//! glintd, always exits 0, and takes at most ~1.5 s even when Glint is down.
//!
//! It also tells the agent what Glint saw, through Claude Code's `additionalContext`: at session
//! start, that Glint is running and which recent failures this project has; on each prompt, only
//! the failures that are new since the previous prompt. That puts runtime failures the agent
//! cannot see in a terminal (a request in the browser, a queue worker) in front of it, without
//! it having to think of asking. Nothing is printed when there is nothing new.
//!
//! After a shell command (PostToolUse of Bash), the failures programs recorded while it ran: the
//! command's own output often hides them (a server's log, an HTTP 500 with an empty body, an
//! exception a script catches and logs), and agents in the A/B runs never thought to ask
//! (docs/benchmarks/mcp.md). This has its own mark, so the Stop guard still counts from the
//! turn's start.
//!
//! And when the agent wants to stop, programs of this project that failed during its turn keep
//! it going once: it is told what failed and asked to fix it or say why it is expected (Claude
//! Code's Stop `decision: block`; never twice in a row; `GLINT_STOP_GUARD=0` turns it off).
//!
//! Codex, Gemini CLI, Cursor and GitHub Copilot run it as `glint hook --agent <name>`: `adapt`
//! turns their payloads into Claude Code's and the reply into their format, so all of the above
//! works the same for them (docs/design/agent-hooks.md).

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use glint_protocol::Envelope;

pub mod adapt;
use adapt::Agent;
use serde_json::{Value, json};

pub fn run(base: &str, agent: &str) -> Result<(), String> {
    let mut body = Vec::new();
    if std::io::stdin().read_to_end(&mut body).is_err() || body.is_empty() {
        return Ok(());
    }
    let Some(mut agent) = Agent::parse(agent) else { return Ok(()) };
    let Ok(raw) = serde_json::from_slice::<Value>(&body) else { return Ok(()) };
    // Cursor also runs Claude Code's hooks (~/.claude/settings.json), with its own payloads.
    // When Glint's Cursor hook is installed it handles the event; otherwise this one does, as
    // Cursor's.
    if agent == Agent::Claude && adapt::from_cursor(&raw) {
        if cursor_has_glint() {
            return Ok(());
        }
        agent = Agent::Cursor;
    }
    let _ = AGENT.set(agent.id());
    let raw_event = raw["hook_event_name"].as_str().unwrap_or("").to_owned();
    let Some(mut hook) = adapt::normalize(agent, &raw) else { return Ok(()) };
    // At session start, the app the agent runs in (its terminal's or editor's bundle id), so
    // Open in editor follows it (glint_core::detect::editor). Nothing else of the environment.
    if hook["hook_event_name"] == "SessionStart"
        && let Some(h) = glint_core::detect::Host::from_env()
        && let Ok(h) = serde_json::to_value(h)
    {
        hook["glint_host"] = h;
    }
    // One budget for the whole hook, under the 5 s the agents give it: no call starts once it is
    // spent, and each may take 600 ms, so a busy glintd costs the agent a missing line, never a
    // killed hook. Tool calls other than a shell command only record the step (and, for a file,
    // one lookup): 300 ms each, so a slow glintd barely slows each Read or Grep.
    let shell = hook["tool_name"] == "Bash" || !matches!(hook["hook_event_name"].as_str(), Some("PreToolUse" | "PostToolUse" | "PostToolUseFailure" | "PermissionRequest"));
    let (budget, per_call) = if shell { (HOOK_BUDGET, Duration::from_millis(600)) } else { (Duration::from_millis(300), Duration::from_millis(300)) };
    let http = crate::client::builder()
        .timeout_connect(Duration::from_millis(300))
        .timeout(per_call)
        .middleware(Budget(std::time::Instant::now() + budget))
        .build();
    // Errors are deliberately ignored: a debugging aid must never block the agent.
    let _ = http.post(&format!("{base}/v1/hooks/{}", agent.id())).set("Content-Type", "application/json").send_string(&hook.to_string());
    if let Some(out) = context(&http, base, &hook).and_then(|reply| adapt::render(agent, &raw_event, &reply)) {
        println!("{out}");
    }
    Ok(())
}

/// When a hook stops starting calls to glintd: with the last call's 600 ms, well under the
/// agents' 5 s timeout, leaving room for the process itself and `git status`.
const HOOK_BUDGET: Duration = Duration::from_millis(2500);

/// Lets a request start only before the hook's deadline (ureq fixes a request's own timeout
/// before middleware runs, so the agent's per-call timeout bounds the last one).
struct Budget(std::time::Instant);

impl ureq::Middleware for Budget {
    #[allow(clippy::result_large_err)] // ureq's middleware signature
    fn handle(&self, req: ureq::Request, next: ureq::MiddlewareNext) -> Result<ureq::Response, ureq::Error> {
        if std::time::Instant::now() >= self.0 {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the hook's time is spent").into());
        }
        next.handle(req)
    }
}

/// The agent this hook runs for (`claude-code`, `codex`, `gemini-cli`, `cursor`): what
/// `record` reports to glintd.
static AGENT: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

fn agent_id() -> &'static str {
    AGENT.get().copied().unwrap_or("claude-code")
}

/// Whether `~/.cursor/hooks.json` runs Glint's Cursor hook.
fn cursor_has_glint() -> bool {
    std::env::var_os("HOME").is_some_and(|h| std::fs::read_to_string(PathBuf::from(h).join(".cursor/hooks.json")).is_ok_and(|t| t.contains("hook --agent cursor")))
}

/// How many failures one hook asks glintd for, and how many it lists; the rest are counted.
const FETCH: usize = 200;
const SHOWN: usize = 5;

/// The `additionalContext` reply for SessionStart and UserPromptSubmit, if there is news.
fn context(http: &ureq::Agent, base: &str, hook: &Value) -> Option<String> {
    let event = hook["hook_event_name"].as_str()?;
    // The Settings page (or config.toml, or GLINT_AGENT_CONTEXT / GLINT_STOP_GUARD) can turn these off.
    let (settings, _) = glint_core::config::load();
    if event == "Stop" {
        return settings.stop_guard.then(|| stop_guard(http, base, hook)).flatten();
    }
    if event == "PostToolUse" || event == "PostToolUseFailure" {
        if !settings.agent_context {
            return None;
        }
        return match hook["tool_name"].as_str() {
            Some("Read" | "Edit" | "MultiEdit" | "Write" | "NotebookEdit") if event == "PostToolUse" => file_line(http, base, hook),
            _ => after_command(http, base, hook),
        };
    }
    if event == "SessionStart" {
        // A Mac that got a new CLI without the app (built from source, Linux) still loads the old
        // SDK copies: bring them up to this version. Reading the stamp is all it costs after that.
        if let Some(home) = std::env::var_os("HOME") {
            let _ = crate::install::refresh_sdk(std::path::Path::new(&home));
        }
    }
    if event != "SessionStart" && event != "UserPromptSubmit" {
        return None;
    }
    let cwd = hook["cwd"].as_str()?;
    let session = hook["session_id"].as_str().unwrap_or("unknown");
    let project = glint_core::project::resolve(cwd).map(|r| r.project).or_else(|| glint_core::project::folder_name(cwd))?;
    let seen = state_file(session);
    let last_seen = seen.as_deref().and_then(read_mark);
    if !settings.agent_context {
        // Nothing to say, but the Stop guard counts from where this turn began.
        if let (Some(f), Some(id)) = (&seen, newest_id(http, base)) {
            write_mark(f, &id);
        }
        return None;
    }

    let mut url = format!("{base}/v1/events?project={}&level=error&expected=false&limit={FETCH}", enc(&project));
    if event == "UserPromptSubmit"
        && let Some(id) = &last_seen
    {
        url.push_str(&format!("&after={}", enc(id)));
    }
    // Not running: nothing to say (an agent cannot act on it, and it costs every session tokens).
    let got: Value = http.get(&url).call().ok()?.into_json().ok()?;
    let events: Vec<Envelope> = serde_json::from_value(got["events"].clone()).ok()?;
    let capped = events.len() >= FETCH;
    // The agent's own failed tool calls are already in front of it; only programs count, and only
    // those of this checkout: another worktree of the same repository is another agent's work.
    let here = Checkouts::new(cwd);
    let mut fails: Vec<&Envelope> = events.iter().filter(|e| e.origin.lang.as_deref() != Some("agent") && here.owns(e)).collect();
    if event == "SessionStart" {
        let day_ago = chrono::Utc::now() - chrono::Duration::hours(24);
        fails.retain(|e| e.ts > day_ago);
    }
    // Remember where we are, so the next prompt reports only what is new: the newest error seen,
    // or, when there is none yet, the newest event of any kind.
    if let Some(f) = &seen {
        let mark = match events.last() {
            Some(e) => Some(e.id.clone()),
            None if last_seen.is_none() => newest_id(http, base),
            None => None,
        };
        if let Some(mark) = mark {
            write_mark(f, &mark);
        }
    }

    if event == "SessionStart"
        && let Some(dir) = seen.as_ref().and_then(|f| f.parent())
    {
        prune_state(dir);
    }

    let listed = grouped(&fails);
    let more = more_line(listed.len(), capped, &project, if event == "UserPromptSubmit" { last_seen.as_deref() } else { None });
    let text = if event == "SessionStart" {
        // Silent unless there is something to act on: this checkout's failures (one line naming
        // the newest, so an agent asked to fix "what broke last night" knows Glint saw it), the
        // findings of the last day, and Glint's tools missing from this agent.
        let parts: Vec<String> = [session_line(&project, &listed, fails.len(), cwd), findings_line(http, base, &project), mcp_missing_line(cwd, base)].into_iter().flatten().collect();
        if parts.is_empty() {
            return None;
        }
        parts.join("\n")
    } else {
        if fails.is_empty() || last_seen.is_none() {
            return None;
        }
        format!(
            "Glint recorded {}{} new failure{} in {project} since the last prompt (programs, not your tools):\n{}{more}\nglint_last_error gives the newest one's stack and values; glint_events id=<id> any of them.",
            if capped { "at least " } else { "" },
            fails.len(),
            if fails.len() == 1 { "" } else { "s" },
            list(&listed, here.root.as_deref())
        )
    };
    let ids: Vec<String> = fails.iter().rev().take(SHOWN).map(|e| e.id.clone()).collect();
    record(http, base, session, &project, glint_core::agents::HOOK_CONTEXT, &ids, json!({ "event": event, "failures": fails.len() }));
    Some(json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": text } }).to_string())
}

/// Program failures recorded while the agent's shell command ran, as PostToolUse context.
fn after_command(http: &ureq::Agent, base: &str, hook: &Value) -> Option<String> {
    if hook["tool_name"].as_str() != Some("Bash") {
        return None;
    }
    let event = hook["hook_event_name"].as_str()?;
    let cwd = hook["cwd"].as_str()?;
    let session = hook["session_id"].as_str().unwrap_or("unknown");
    let project = glint_core::project::resolve(cwd).map(|r| r.project).or_else(|| glint_core::project::folder_name(cwd))?;
    let turn = state_file(session)?;
    let own = turn.with_extension("tool");
    // From the last command we reported on, else from the session's or turn's start.
    let Some(mark) = read_mark(&own).or_else(|| read_mark(&turn)) else {
        if let Some(id) = newest_id(http, base) {
            write_mark(&own, &id);
        }
        return None;
    };
    let url = format!("{base}/v1/events?project={}&level=error&expected=false&limit={FETCH}&after={}", enc(&project), enc(&mark));
    let got: Value = http.get(&url).call().ok()?.into_json().ok()?;
    let events: Vec<Envelope> = serde_json::from_value(got["events"].clone()).ok()?;
    if let Some(newest) = events.last() {
        write_mark(&own, &newest.id);
    }
    let here = Checkouts::new(cwd);
    let programs: Vec<&Envelope> = events.iter().filter(|e| e.origin.lang.as_deref() != Some("agent") && here.owns(e)).collect();
    // At most one of three lines per command: what failed (Glint recorded failures), else "tests
    // passed, but N new failures inside" (a passing test command with expected ones), else the
    // blind spot (the output shows a failure and Glint recorded none).
    if programs.is_empty() {
        // A test command that passed: what failed inside it was expected, so only signatures no
        // earlier passing run had get one short line.
        let green = if event == "PostToolUse" { green_line(http, base, hook, session, here.root.as_deref()) } else { None };
        // The command failed in its output, yet Glint recorded no failure for this project: Glint
        // is blind here (errors caught and logged to a file, tests printed as text). Said once
        // per session and project, so the agent tells the user on the first failure, not later.
        if green.is_none() && command_failed(hook) && first_blind(&turn, &project) {
            record(http, base, session, &project, glint_core::agents::HOOK_CONTEXT, &[], json!({ "event": event, "blind": true }));
            return Some(json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": BLIND } }).to_string());
        }
        // A command that ran clean: the Stop guard's evidence that an earlier failure is fixed
        // even when the passing run recorded nothing (a script that prints and exits).
        write_mark(&turn.with_extension("clean"), &chrono::Utc::now().to_rfc3339());
        if green.is_none()
            && !command_failed(hook)
            && let Some(text) = fixed_line(&turn, hook)
        {
            record(http, base, session, &project, glint_core::agents::HOOK_CONTEXT, &[], json!({ "event": event, "fixed": true }));
            return Some(json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": text } }).to_string());
        }
        let (text, ids) = green?;
        record(http, base, session, &project, glint_core::agents::HOOK_CONTEXT, &ids, json!({ "event": event, "new_in_tests": ids.len() }));
        return Some(json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": text } }).to_string());
    }
    let capped = events.len() >= FETCH;
    let ids: Vec<String> = programs.iter().rev().take(SHOWN).map(|e| e.id.clone()).collect();
    // Sharp: what failed and where, once per problem, then the one call that tells more. The
    // command's own output often hides it (a server's log, a bare 500, an exception caught and logged).
    let listed = grouped(&programs);
    let n = programs.iter().filter(|e| !covered(e, &programs)).count();
    // For the newest failure with a stack: the values its frames held, and where the bad value
    // came in when it was a parameter (the code index). The whole report stays near 400 bytes.
    let newest = listed.iter().rev().find(|(e, _)| e.payload["frames"].is_array()).map(|(e, _)| *e);
    let values = newest.and_then(glint_core::values::line).map(|l| format!("\n  {l}")).unwrap_or_default();
    let code = newest.map(|e| code_lines(http, base, &e.id, cwd)).unwrap_or_default();
    // The most telling difference from the last passing run of the same request, test or
    // script, only when there is one: one line under ~140 bytes.
    let differs = if event == "PostToolUse" { listed.last().and_then(|(e, _)| diff_line(http, base, e)).unwrap_or_default() } else { String::new() };
    // Only failing tests: say so, the runner's own output may have scrolled away.
    let what = if listed.iter().all(|(e, _)| e.payload["test"].is_object()) { "tests failed" } else { "a program failed" };
    let text = format!(
        "Glint: {what} while that command ran{}:\n{}{values}{code}{differs}{}\nglint_last_error: stack and what ran before it.",
        if n > 1 { format!(" ({}{n} failures)", if capped { "at least " } else { "" }) } else { String::new() },
        list(&listed, here.root.as_deref()),
        more_line(listed.len(), capped, &project, Some(&mark))
    );
    let code_n = code.matches('\n').count();
    remember_reported(&turn, hook, &list(&listed, here.root.as_deref()));
    record(http, base, session, &project, glint_core::agents::HOOK_CONTEXT, &ids, json!({ "event": event, "failures": programs.len(), "code_lines": code_n }));
    Some(json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": text } }).to_string())
}

/// After a test command that passed: one line for failures inside it whose signature no earlier
/// passing test run of the project had, each named once per session. "Tests passed, but 1 new
/// failure inside: TypeError: bad port at check-ai.js:1019. glint_events id=… has it." `None`
/// when nothing is new. Under ~200 bytes, one local request.
fn green_line(http: &ureq::Agent, base: &str, hook: &Value, session: &str, root: Option<&std::path::Path>) -> Option<(String, Vec<String>)> {
    let id = format!("cc-{session}-{}", hook["tool_use_id"].as_str()?);
    let r: Value = http.get(&format!("{base}/v1/tests?id={}", enc(&id))).call().ok()?.into_json().ok()?;
    let fails = r["tests"][0]["failures"].as_array()?;
    let told_file = state_file(session)?.with_extension("sigs");
    let told = std::fs::read_to_string(&told_file).unwrap_or_default();
    let new: Vec<&Value> = fails.iter().filter(|f| f["new"] == true && f["signature"].as_str().is_some_and(|s| !told.lines().any(|l| l == s))).collect();
    let first = new.first()?;
    let sigs: String = new.iter().filter_map(|f| f["signature"].as_str()).map(|s| format!("{s}\n")).collect();
    let _ = std::fs::write(&told_file, format!("{told}{sigs}"));
    let what: String = first["title"].as_str().unwrap_or("a failure").chars().take(60).collect();
    let at = first["file"]
        .as_str()
        .map(|f| {
            let f = local_path(f, root);
            let short = if f.len() > 32 { f.rsplit('/').next().unwrap_or(&f).to_owned() } else { f };
            format!(" at {short}{}", first["line"].as_u64().map(|l| format!(":{l}")).unwrap_or_default())
        })
        .unwrap_or_default();
    let last_id = first["last_id"].as_str().unwrap_or("");
    let text = if new.len() == 1 {
        format!("Tests passed, but 1 new failure inside: {what}{at}. glint_events id={last_id} has it.")
    } else {
        format!("Tests passed, but {} new failures inside, first {what}{at}. glint_problems lists them.", new.len())
    };
    Some((text, new.iter().filter_map(|f| f["last_id"].as_str().map(str::to_owned)).collect()))
}

/// The blind-spot line: under 250 bytes.
const BLIND: &str = "Glint recorded nothing during this failure: this project catches its errors or prints tests as text. Add temporary glint() calls in the catch or at the failing check, rerun, read them with glint_wait_for, then remove them.";

/// Whether a Bash command failed by what it printed: failing tests (a runner's FAIL lines or
/// summary counts, an AssertionError), or a non-zero exit whose output has an error line or an
/// exception. A non-zero exit alone is not enough (`grep` with no match, `test -f`, `diff`).
fn command_failed(hook: &Value) -> bool {
    let r = &hook["tool_response"];
    let text: String = [&r["stdout"], &r["stderr"], &hook["error"]].iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join("\n");
    if text.is_empty() {
        return false;
    }
    let mut scan = crate::testrun::OutputScan::default();
    let mut error_line = false;
    for line in text.lines().take(5000) {
        scan.line(line);
        if line.contains("AssertionError") || crate::lines::shows_test_failure(&crate::lines::strip_ansi(line)) {
            return true;
        }
        error_line = error_line || crate::lines::sniff_level(line).is_some_and(|l| l >= glint_protocol::Level::Error) || crate::stack::is_head(line);
    }
    if !scan.fails.is_empty() || scan.counts.failed + scan.counts.errors > 0 {
        return true;
    }
    let nonzero = hook["hook_event_name"] == "PostToolUseFailure" || r.get("exit_code").and_then(Value::as_i64).is_some_and(|c| c != 0);
    nonzero && error_line
}

/// True the first time in this session for `project` (and remembers it).
fn first_blind(turn: &std::path::Path, project: &str) -> bool {
    let f = turn.with_extension("blind");
    let seen = std::fs::read_to_string(&f).unwrap_or_default();
    if seen.lines().any(|l| l == project) {
        return false;
    }
    let _ = std::fs::write(&f, format!("{seen}{project}\n"));
    true
}

/// Days of failures the file line looks back.
const FILE_DAYS: u32 = 7;

/// When the agent opens or edits a file that failed at runtime lately, one line saying so: "Glint:
/// this file failed 3 times in the last 7 days, last KeyError: 'gbp' at line 12 (2 h ago)  currency='gbp'".
/// Nothing for other files; once per file per session (only the files it was told about are
/// remembered, so a file that fails later is still named).
fn file_line(http: &ureq::Agent, base: &str, hook: &Value) -> Option<String> {
    let input = &hook["tool_input"];
    let file = input["file_path"].as_str().or_else(|| input["notebook_path"].as_str())?;
    let cwd = hook["cwd"].as_str()?;
    let session = hook["session_id"].as_str().unwrap_or("unknown");
    let project = glint_core::project::resolve(cwd).map(|r| r.project).or_else(|| glint_core::project::folder_name(cwd))?;
    let told = state_file(session)?.with_extension("files");
    let already = std::fs::read_to_string(&told).unwrap_or_default();
    if already.lines().any(|l| l == file) {
        return None;
    }
    let url = format!("{base}/v1/failures/file?project={}&file={}&days={FILE_DAYS}", enc(&project), enc(file));
    let r: Value = http.get(&url).call().ok()?.into_json().ok()?;
    // A file many others use and no test mentions: said once, when the agent edits it.
    let edits = matches!(hook["tool_name"].as_str(), Some("Edit" | "MultiEdit" | "Write"));
    let fragile = if edits { fragile_note(http, base, &project, cwd, file) } else { None };
    let Some(n) = r["count"].as_u64().filter(|n| *n > 0) else {
        let text = fragile?;
        let _ = std::fs::write(&told, format!("{already}{file}\n"));
        record(http, base, session, &project, glint_core::agents::HOOK_CONTEXT, &[], json!({ "event": "PostToolUse", "file": file, "fragile": true }));
        return Some(json!({ "hookSpecificOutput": { "hookEventName": "PostToolUse", "additionalContext": text } }).to_string());
    };
    let last = &r["last"];
    let mins = last["minutes_ago"].as_i64().unwrap_or(0);
    let ago = if mins < 60 { format!("{mins} min ago") } else if mins < 48 * 60 { format!("{} h ago", mins / 60) } else { format!("{} days ago", mins / 1440) };
    let at = last["line"].as_u64().map(|l| format!(" at line {l}")).unwrap_or_default();
    let values = last["values"].as_str().filter(|v| v.len() <= 100).map(|v| format!("  {v}")).unwrap_or_default();
    let _ = std::fs::write(&told, format!("{already}{file}\n"));
    let mut text = format!(
        "Glint: this file failed {} in the last {FILE_DAYS} days, last {}{at} ({ago}){values}.",
        if n == 1 { "once".to_owned() } else { format!("{n} times") },
        last["what"].as_str().unwrap_or("an error")
    );
    if let Some(f) = fragile {
        text = format!("{text}\n{f}");
    }
    let ids: Vec<String> = last["id"].as_str().map(|s| vec![s.to_owned()]).unwrap_or_default();
    record(http, base, session, &project, glint_core::agents::HOOK_CONTEXT, &ids, json!({ "event": "PostToolUse", "file": file, "failures": n }));
    Some(json!({ "hookSpecificOutput": { "hookEventName": "PostToolUse", "additionalContext": text } }).to_string())
}

/// After the agent edits a file that many files use and no test mentions, or where slow queries
/// start, one line from the fragile index (cached only, so it never waits): "Glint: careful with
/// this file: 14 files use it and no test mentions it. glint_callers names them." `None` otherwise.
fn fragile_note(http: &ureq::Agent, base: &str, project: &str, cwd: &str, file: &str) -> Option<String> {
    let root = Checkouts::new(cwd).root?;
    let rel = std::path::Path::new(file).strip_prefix(&root).ok()?.to_str()?.to_owned();
    let url = format!("{base}/v1/fragile?project={}&root={}&path={}&cached=1&limit=1", enc(project), enc(&root.to_string_lossy()), enc(&rel));
    let r: Value = http.get(&url).call().ok()?.into_json().ok()?;
    let spot = r["spots"].as_array()?.iter().find(|s| s["path"].as_str() == Some(rel.as_str()))?;
    let fan_in = spot["fan_in"].as_u64().unwrap_or(0);
    let untested = spot["tested"] == Value::Bool(false);
    let slow = spot["slow_queries"].as_u64().unwrap_or(0);
    let mut why = Vec::new();
    // Many users alone is a core file doing its job; many users and no test is the risk.
    if fan_in >= FRAGILE_FAN_IN && untested {
        why.push(format!("{fan_in} files use it and no test mentions it"));
    }
    if slow > 0 {
        why.push(format!("{slow} slow quer{} start here", if slow == 1 { "y" } else { "ies" }));
    }
    if why.is_empty() {
        return None;
    }
    let check = if fan_in >= FRAGILE_FAN_IN && untested { " glint_callers names them." } else { "" };
    Some(format!("Glint: careful with this file: {}.{check}", why.join(", ")))
}

/// How many importing files make a file worth a word when an agent edits it.
const FRAGILE_FAN_IN: u64 = 8;

/// SessionStart: findings of the last day (N+1 queries, slow SQL, slower runs, flaky tests),
/// at most two, one line: nothing failed, but an agent working here should know.
fn findings_line(http: &ureq::Agent, base: &str, project: &str) -> Option<String> {
    let r: Value = http.get(&format!("{base}/v1/findings?project={}", enc(project))).call().ok()?.into_json().ok()?;
    let day_ago = chrono::Utc::now() - chrono::Duration::hours(24);
    let fresh: Vec<&Value> = r["findings"]
        .as_array()?
        .iter()
        .filter(|f| f["last"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).is_some_and(|t| t > day_ago))
        .collect();
    let first = fresh.first()?;
    let name = |f: &Value| -> String { f["title"].as_str().unwrap_or("").chars().take(80).collect() };
    let also = match fresh.len() {
        1 => String::new(),
        2 => format!("; {}", name(fresh[1])),
        n => format!("; {} and {} more", name(fresh[1]), n - 2),
    };
    Some(format!("Glint findings in {project} today (nothing failed, worth a look): {}{also}. glint_problems kind=findings has them.", name(first)))
}

/// SessionStart, when this agent runs Glint's hooks but its config has no Glint MCP server: the
/// agent would see failures named and have no tool to read them. Names the fix.
fn mcp_missing_line(cwd: &str, base: &str) -> Option<String> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let json_has = |p: PathBuf, section: &str| serde_json::from_str::<Value>(&read(p)).ok().is_some_and(|v| v[section].get("glint").is_some());
    let url = format!("{base}/mcp");
    let (has, fix) = match agent_id() {
        "claude-code" => {
            let user = serde_json::from_str::<Value>(&read(home.join(".claude.json"))).unwrap_or_default();
            let project = user["projects"][cwd]["mcpServers"].get("glint").is_some();
            (user["mcpServers"].get("glint").is_some() || project || json_has(PathBuf::from(cwd).join(".mcp.json"), "mcpServers"), format!("claude mcp add --scope user --transport http glint {url}"))
        }
        "codex" => (read(home.join(".codex/config.toml")).contains("[mcp_servers.glint]"), "glint install --only agents".to_owned()),
        "gemini-cli" => (json_has(home.join(".gemini/settings.json"), "mcpServers"), "glint install --only agents".to_owned()),
        "cursor" => (json_has(home.join(".cursor/mcp.json"), "mcpServers") || json_has(PathBuf::from(cwd).join(".cursor/mcp.json"), "mcpServers"), "glint install --only agents".to_owned()),
        "copilot" => {
            let vscode = if cfg!(target_os = "macos") { home.join("Library/Application Support/Code/User/mcp.json") } else { home.join(".config/Code/User/mcp.json") };
            (json_has(vscode, "servers") || json_has(PathBuf::from(cwd).join(".vscode/mcp.json"), "servers"), "glint install --only agents".to_owned())
        }
        _ => return None,
    };
    (!has).then(|| format!("Glint's hooks run here, but its MCP server is not set up for this agent, so glint_last_error and the other Glint tools are missing in this session. Fix: run `{fix}`, then start a new session."))
}

/// Remembers what was reported after a shell command, so a later clean run of the same command
/// can say the failure is gone.
fn remember_reported(turn: &std::path::Path, hook: &Value, listed: &str) {
    let Some(cmd) = hook["tool_input"]["command"].as_str().map(|c| c.split_whitespace().collect::<Vec<_>>().join(" ")) else { return };
    let first = listed.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").trim_start_matches(['-', '•', ' ']).chars().take(140).collect::<String>();
    if cmd.is_empty() || first.is_empty() || cmd.contains('\t') {
        return;
    }
    let f = turn.with_extension("reported");
    let kept: Vec<String> = std::fs::read_to_string(&f).unwrap_or_default().lines().filter(|l| l.split('\t').next() != Some(cmd.as_str())).map(str::to_owned).collect();
    let mut all = kept;
    all.push(format!("{cmd}\t{first}"));
    let start = all.len().saturating_sub(20);
    let _ = std::fs::write(&f, all[start..].join("\n") + "\n");
}

/// The same command that failed earlier in this session ran clean: "Glint: nothing failed this
/// time; the failure from the earlier run of this command did not happen again: KeyError … ".
/// Said once per command and failure.
fn fixed_line(turn: &std::path::Path, hook: &Value) -> Option<String> {
    let cmd = hook["tool_input"]["command"].as_str()?.split_whitespace().collect::<Vec<_>>().join(" ");
    let f = turn.with_extension("reported");
    let text = std::fs::read_to_string(&f).ok()?;
    let (hit, rest): (Vec<&str>, Vec<&str>) = text.lines().partition(|l| l.split('\t').next() == Some(cmd.as_str()));
    let what = hit.first()?.split_once('\t')?.1.to_owned();
    let _ = std::fs::write(&f, rest.iter().map(|l| format!("{l}\n")).collect::<String>());
    Some(format!("Glint: nothing failed this time; the failure from the earlier run of this command did not happen again: {what}."))
}

/// Where failure `id`'s bad value came in, from the code index, when it was a parameter of the
/// failing function; empty otherwise or while indexing. glintd waits at most
/// 300 ms for a first index, so the report stays quick.
/// "\n  differs from the last passing run: sql SELECT … FROM coupons WHERE code = ?: 0 rows, was 1 row",
/// or `None` when the run has no passing run of the same thing to compare with.
fn diff_line(http: &ureq::Agent, base: &str, e: &Envelope) -> Option<String> {
    let url = format!("{base}/v1/runs/diff?run={}&project={}", enc(&e.run), enc(&e.project));
    let r: Value = http.get(&url).call().ok()?.into_json().ok()?;
    let d = &r["diff"];
    d["base"]["run"].as_str()?;
    let h = d["headline"].as_str()?;
    let h: String = if h.chars().count() > 110 { format!("{}…", h.chars().take(109).collect::<String>()) } else { h.to_owned() };
    let rel = if d["base_is"] == "after" { "the next passing run" } else { "the last passing run" };
    Some(format!("\n  differs from {rel}: {h}"))
}

fn code_lines(http: &ureq::Agent, base: &str, id: &str, cwd: &str) -> String {
    let url = format!("{base}/v1/graph/failure?id={}&root={}&wait_ms=300", enc(id), enc(cwd));
    let Some(r) = http.get(&url).call().ok().and_then(|r| r.into_json::<Value>().ok()) else { return String::new() };
    r["origin"].as_str().map(|l| format!("\n  {l}")).unwrap_or_default()
}

/// SessionStart's one line, or `None` when nothing failed: "Glint saw 3 failures in shop in the
/// last 24 h; newest KeyError: 'gbp' at fx/convert.py:6 (2 h ago, 3 times). glint_last_error has
/// its stack and values."
fn session_line(project: &str, listed: &[(&Envelope, Option<String>)], n: usize, cwd: &str) -> Option<String> {
    let (e, note) = listed.last()?;
    let p = &e.payload;
    let what = match (p["class"].as_str(), p["message"].as_str()) {
        (Some(c), Some(m)) => format!("{c}: {m}"),
        (None, Some(m)) => m.to_owned(),
        (Some(c), None) => c.to_owned(),
        _ => p["name"].as_str().map_or_else(|| e.kind.clone(), str::to_owned),
    };
    let what: String = what.chars().take(100).collect();
    let (file, line) = throw_site(e);
    let at = file
        .map(|f| {
            let short = local_path(&f, Checkouts::new(cwd).root.as_deref());
            format!(" at {short}{}", line.map(|l| format!(":{l}")).unwrap_or_default())
        })
        .unwrap_or_default();
    let mins = (chrono::Utc::now() - e.ts).num_minutes();
    let ago = if mins < 60 { format!("{mins} min ago") } else { format!("{} h ago", mins / 60) };
    let times = note.as_deref().map(|t| format!(", {t}")).unwrap_or_default();
    let kinds = if listed.len() > 1 { format!(" ({} kinds)", listed.len()) } else { String::new() };
    Some(format!(
        "Glint saw {n} failure{} in {project} in the last 24 h{kinds}; newest {what}{at} ({ago}{times}). glint_last_error has its stack and values.",
        if n == 1 { "" } else { "s" }
    ))
}

/// `\n(12 more not shown: …)` when a list was cut, with the query that lists them all.
fn more_line(total: usize, capped: bool, project: &str, after: Option<&str>) -> String {
    if total <= SHOWN {
        return String::new();
    }
    let n = total - SHOWN;
    let after = after.map(|a| format!(" after={a}")).unwrap_or_default();
    format!(
        "\n({}{n} more not shown; glint_problems project={project} groups them, glint_events project={project} level=error{after} lists each)",
        if capped { "at least " } else { "" }
    )
}

/// The newest stored event of any kind: where counting starts when nothing was seen yet.
fn newest_id(http: &ureq::Agent, base: &str) -> Option<String> {
    http.get(&format!("{base}/v1/events?limit=1"))
        .call()
        .ok()
        .and_then(|r| r.into_json::<Value>().ok())
        .and_then(|v| v["events"][0]["id"].as_str().map(str::to_owned))
}

fn read_mark(f: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(f).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn write_mark(f: &std::path::Path, id: &str) {
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(f, id);
}

/// Failures of this project's programs since the turn began keep the agent from stopping, once.
fn stop_guard(http: &ureq::Agent, base: &str, hook: &Value) -> Option<String> {
    let cwd = hook["cwd"].as_str()?;
    let project = glint_core::project::resolve(cwd).map(|r| r.project).or_else(|| glint_core::project::folder_name(cwd))?;
    let session = hook["session_id"].as_str().unwrap_or("unknown");
    if hook["stop_hook_active"] == true {
        outcome(http, base, session, &project);
        return None;
    }
    let seen = state_file(session)?;
    let Some(mark) = read_mark(&seen) else {
        // The session's start was never marked (Glint was down then, or the hooks were added
        // mid-session): this turn's failures cannot be told from older ones, but the next
        // turn's can.
        if let Some(id) = newest_id(http, base) {
            write_mark(&seen, &id);
        }
        return None;
    };
    let url = format!("{base}/v1/events?project={}&level=error&expected=false&limit={FETCH}&after={}", enc(&project), enc(&mark));
    let got: Value = http.get(&url).call().ok()?.into_json().ok()?;
    let events: Vec<Envelope> = serde_json::from_value(got["events"].clone()).ok()?;
    let capped = events.len() >= FETCH;
    if let Some(newest) = events.last() {
        write_mark(&seen, &newest.id); // reported once
    }
    let here = Checkouts::new(cwd);
    let mut programs: Vec<&Envelope> = events.iter().filter(|e| e.origin.lang.as_deref() != Some("agent") && here.owns(e)).collect();
    // The agent changed the code after these failures and then ran a command that recorded no
    // failure: most likely the rerun that shows the fix. Only failures after the last edit count.
    let clean = read_mark(&seen.with_extension("clean")).and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok()).map(|t| t.with_timezone(&chrono::Utc));
    if let (Some(clean), Some(edit)) = (clean, here.last_edit())
        && clean > edit
    {
        programs.retain(|e| e.ts > edit);
    }
    if programs.is_empty() {
        return None;
    }
    // A failure whose code was edited after it happened is often the agent reproducing the bug
    // before fixing it. It is left out only when a later run of the same program passed;
    // otherwise it is listed as possibly fixed.
    let runs: Vec<Value> = http
        .get(&format!("{base}/v1/runs?project={}&limit=200", enc(&project)))
        .call()
        .ok()
        .and_then(|r| r.into_json::<Value>().ok())
        .and_then(|v| v["runs"].as_array().cloned())
        .unwrap_or_default();
    let fails: Vec<(&Envelope, Option<String>)> = programs
        .iter()
        .copied()
        .filter(|e| !covered(e, &programs))
        .filter_map(|e| {
            // A later run of the same program passed: fixed, wherever the fix went (the cause is
            // often in a caller, not in the file that threw).
            if passed_later(e, &runs) {
                return None;
            }
            let Some(file) = edited_since(e) else { return Some((e, None)) };
            Some((e, Some(format!("possibly fixed: {file} changed after it; rerun to confirm"))))
        })
        .collect();
    if fails.is_empty() {
        return None;
    }
    let ids: Vec<String> = fails.iter().map(|(e, _)| e.id.clone()).collect();
    if let Some(dir) = seen.parent() {
        let _ = std::fs::write(dir.join(format!("{}.guard", safe_name(session))), ids.join("\n"));
    }
    record(http, base, session, &project, glint_core::agents::HOOK_STOP_GUARD, &ids, json!({ "failures": ids.len() }));
    let reason = format!(
        "Before you finish: Glint recorded {}{} failure{} in {project} while you worked on this turn (programs, not your tools):\n{}{}\n\
         Look at them (glint_last_error, or glint_events id=<id>, has the stack and values) and fix what your change broke, or tell the user \
         why they are expected. You will not be stopped twice.",
        if capped { "at least " } else { "" },
        fails.len(),
        if fails.len() == 1 { "" } else { "s" },
        list(&fails, here.root.as_deref()),
        more_line(fails.len(), capped, &project, Some(&mark))
    );
    Some(json!({ "decision": "block", "reason": reason }).to_string())
}

/// A run of the same program (its first event came from the same file) started after the
/// failure and recorded no error.
fn passed_later(e: &Envelope, runs: &[Value]) -> bool {
    let entry = runs
        .iter()
        .find(|r| r["run"] == e.run.as_str())
        .and_then(|r| r["file"].as_str().map(str::to_owned))
        .or_else(|| e.origin.file.clone());
    let Some(entry) = entry else { return false };
    runs.iter().any(|r| {
        r["run"] != e.run.as_str()
            && r["file"].as_str() == Some(entry.as_str())
            && r["errors"].as_u64() == Some(0)
            && r["first"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).is_some_and(|t| t > e.ts)
    })
}

/// The agent stops again after the Stop guard sent it back: did it change the code a failure came
/// from (fixed) or only answer (explained)? Recorded once per guard.
fn outcome(http: &ureq::Agent, base: &str, session: &str, project: &str) {
    let Some(dir) = state_file(session).and_then(|f| f.parent().map(std::path::Path::to_path_buf)) else { return };
    let file = dir.join(format!("{}.guard", safe_name(session)));
    let Ok(ids) = std::fs::read_to_string(&file) else { return };
    let _ = std::fs::remove_file(&file);
    let ids: Vec<String> = ids.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
    let fixed = ids.iter().any(|id| {
        http.get(&format!("{base}/v1/events/{}", enc(id)))
            .call()
            .ok()
            .and_then(|r| r.into_json::<Envelope>().ok())
            .is_some_and(|e| edited_since(&e).is_some())
    });
    let what = if fixed { "fixed" } else { "explained" };
    record(http, base, session, project, glint_core::agents::HOOK_STOP_OUTCOME, &ids, json!({ "outcome": what }));
}

/// Tells glintd what a hook did (`glint stats`, the Agents view). Best effort.
fn record(http: &ureq::Agent, base: &str, session: &str, project: &str, action: &str, ids: &[String], detail: Value) {
    let body = json!({ "agent": agent_id(), "session": session, "project": project, "action": action, "events": ids, "detail": detail });
    let _ = http.post(&format!("{base}/v1/agents/activity")).set("Content-Type", "application/json").send_string(&body.to_string());
}

/// Where a failure was thrown (first app frame), else where it was reported.
fn throw_site(e: &Envelope) -> (Option<String>, Option<u64>) {
    let frame = e.payload["frames"].as_array().and_then(|fs| fs.iter().find(|f| f["vendor"] != true && f["file"].is_string()));
    match frame {
        Some(f) => (f["file"].as_str().map(str::to_owned), f["line"].as_u64()),
        None => (e.origin.file.clone(), e.origin.line.map(u64::from)),
    }
}

/// The file the failure came from, when it was changed after the failure.
fn edited_since(e: &Envelope) -> Option<String> {
    let file = throw_site(e).0?;
    let changed = std::fs::metadata(&file).and_then(|m| m.modified()).ok()?;
    (chrono::DateTime::<chrono::Utc>::from(changed) > e.ts).then_some(file)
}

/// One line per problem (failures with one signature), at its newest occurrence: twelve
/// identical errors are one line that says so.
fn grouped<'a>(fails: &[&'a Envelope]) -> Vec<(&'a Envelope, Option<String>)> {
    let mut groups: Vec<(String, &Envelope, usize)> = Vec::new();
    for e in fails.iter().filter(|e| !covered(e, fails)) {
        let sig = glint_core::grouping::signature(e);
        match groups.iter().position(|(s, ..)| *s == sig) {
            Some(i) => {
                let (s, _, n) = groups.remove(i);
                groups.push((s, *e, n + 1));
            }
            None => groups.push((sig, *e, 1)),
        }
    }
    groups.into_iter().map(|(_, e, n)| (e, (n > 1).then(|| format!("{n} times")))).collect()
}

/// A request that answered 500 (its `core.measure`) whose run also recorded the exception behind
/// it: one failure, told once, by the exception.
fn covered(e: &Envelope, all: &[&Envelope]) -> bool {
    e.kind == "core.measure" && all.iter().any(|o| o.run == e.run && o.kind != "core.measure")
}

/// The git checkout the agent works in, to leave out failures from another checkout of the same
/// repository (a sibling worktree, another agent's clone): they share the project name.
struct Checkouts {
    root: Option<PathBuf>,
    seen: std::cell::RefCell<std::collections::HashMap<PathBuf, Option<PathBuf>>>,
}

impl Checkouts {
    fn new(cwd: &str) -> Self {
        let c = Self { root: None, seen: Default::default() };
        let root = c.checkout_of(std::path::Path::new(cwd));
        Self { root, ..c }
    }

    /// The nearest folder above `p` with a `.git` (a folder, or a worktree's `.git` file).
    fn checkout_of(&self, p: &std::path::Path) -> Option<PathBuf> {
        if !p.is_absolute() {
            return None;
        }
        let dir = p.to_path_buf();
        if let Some(r) = self.seen.borrow().get(&dir) {
            return r.clone();
        }
        let r = p.ancestors().find(|d| d.join(".git").exists()).map(std::path::Path::to_path_buf);
        self.seen.borrow_mut().insert(dir, r.clone());
        r
    }

    /// When the working tree last changed: the newest modification time of the files git reports
    /// as changed or new. None outside a checkout or when nothing changed.
    fn last_edit(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        let root = self.root.as_ref()?;
        let out = std::process::Command::new("git")
            // `normal`: a new folder is one entry, not every file in it (a big untracked build
            // output would make each stop slow); its own time still counts.
            .args(["status", "--porcelain", "-z", "--untracked-files=normal"])
            .current_dir(root)
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stdout)
            .split('\0')
            .filter_map(|l| l.get(3..))
            .filter_map(|f| std::fs::metadata(root.join(f)).and_then(|m| m.modified()).ok())
            .max()
            .map(chrono::DateTime::<chrono::Utc>::from)
    }

    /// False only for a failure that happened in another checkout: where it was thrown, else the
    /// process's folder, lies in a git checkout that is not this one. Anything else is kept.
    fn owns(&self, e: &Envelope) -> bool {
        let Some(root) = &self.root else { return true };
        let at = throw_site(e).0.or_else(|| e.origin.cwd.clone());
        let Some(at) = at else { return true };
        let p = std::path::Path::new(&at);
        let dir = if p.is_dir() { p } else { p.parent().unwrap_or(p) };
        self.checkout_of(dir).is_none_or(|c| &c == root)
    }
}

/// A path as the agent's tools take it: relative to the checkout when inside it, and a browser
/// frame's URL (`http://127.0.0.1:8409/js/rules.js`, a dev server that is gone) as the checkout's
/// file it was served from (`public/js/rules.js`) when one folder level finds it.
fn local_path(f: &str, root: Option<&std::path::Path>) -> String {
    let Some(root) = root else { return f.to_owned() };
    if let Ok(rel) = std::path::Path::new(f).strip_prefix(root) {
        return rel.display().to_string();
    }
    let Some(rest) = f.split_once("://").map(|(_, r)| r) else { return f.to_owned() };
    let Some(path) = rest.find('/').map(|i| rest[i + 1..].split(['?', '#']).next().unwrap_or("")) else { return f.to_owned() };
    if path.is_empty() || path.contains("..") {
        return f.to_owned();
    }
    if root.join(path).is_file() {
        return path.to_owned();
    }
    let dirs = std::fs::read_dir(root).into_iter().flatten().flatten().filter(|d| d.path().is_dir());
    for d in dirs {
        if d.path().join(path).is_file() {
            return format!("{}/{path}", d.file_name().to_string_lossy());
        }
    }
    f.to_owned()
}

/// The newest few failures, one line each, with a note when there is one.
fn list(fails: &[(&Envelope, Option<String>)], root: Option<&std::path::Path>) -> String {
    fails
        .iter()
        .rev()
        .take(SHOWN)
        .map(|(e, note)| {
            let p = &e.payload;
            let mut what = match (p["class"].as_str(), p["message"].as_str()) {
                (Some(c), Some(m)) => format!("{c}: {m}"),
                (None, Some(m)) => m.to_owned(),
                (Some(c), None) => c.to_owned(),
                // A request or job that failed: "GET /orders/o2/invoice → 500".
                _ => p["name"].as_str().map_or_else(|| e.kind.clone(), str::to_owned),
            };
            // Caught and logged by the program: how it described it often names the bad input.
            if let Some(log) = p["context"]["log"].as_str() {
                what = format!("{what}, logged as \"{}\"", log.chars().take(80).collect::<String>());
            } else if e.meta.extra.get("handled") == Some(&Value::Bool(true)) {
                what = format!("{what} (caught and logged)");
            }
            // A failing test: its name, and what it expected against what it got.
            let test = &p["test"];
            if let Some(name) = test["name"].as_str() {
                let short = |v: &Value| {
                    let s = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
                    s.chars().take(60).collect::<String>()
                };
                let cmp = if test.get("expected").is_some() || test.get("actual").is_some() {
                    format!(" (expected {}, got {})", short(&test["expected"]), short(&test["actual"]))
                } else {
                    String::new()
                };
                what = format!("test {} failed{cmp}: {what}", name.chars().take(100).collect::<String>());
            }
            let (file, line) = match (test["file"].as_str(), test["line"].as_u64()) {
                (Some(f), Some(l)) => (Some(f.to_owned()), Some(l)),
                _ => throw_site(e),
            };
            // Paths inside this checkout relative to it: shorter, and what the agent's tools take.
            let file = file.map(|f| local_path(&f, root));
            let at = file.map(|f| format!(" at {f}{}", line.map(|l| format!(":{l}")).unwrap_or_default())).unwrap_or_default();
            let note = note.as_deref().map(|n| format!("; {n}")).unwrap_or_default();
            format!("- {}{at} ({}, id {}{note})", what.chars().take(240).collect::<String>(), e.ts.format("%H:%M:%S"), e.id)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Session state files older than a week are left over from finished sessions.
fn prune_state(dir: &std::path::Path) {
    let week = std::time::Duration::from_secs(7 * 24 * 3600);
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age > week)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn safe_name(session: &str) -> String {
    session.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(80).collect()
}

fn state_file(session: &str) -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".glint/hooks").join(format!("{}.last", safe_name(session))))
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Glint's hook settings for `agent`, in the shape of its config file (see `print_config`).
pub fn config(agent: Agent, binary: &str) -> String {
    let command = format!("{} hook --agent {}", crate::agents::shell_quote(binary), agent.flag());
    let entry = |timeout: u64| json!({ "type": "command", "command": command, "timeout": timeout });
    let grouped = |events: &[(&str, bool)], timeout: u64, name: bool| {
        let mut hooks = serde_json::Map::new();
        for (e, matcher) in events {
            let mut h = entry(timeout);
            if name {
                h["name"] = json!("glint");
            }
            let group = if *matcher { json!([{ "matcher": "*", "hooks": [h] }]) } else { json!([{ "hooks": [h] }]) };
            hooks.insert((*e).into(), group);
        }
        json!({ "hooks": hooks })
    };
    let v = match agent {
        Agent::Claude => return claude_code_config(binary),
        // ~/.codex/hooks.json: Claude Code's shape; timeouts in seconds.
        Agent::Codex => grouped(
            &[("SessionStart", false), ("UserPromptSubmit", false), ("PreToolUse", true), ("PostToolUse", true), ("Stop", false), ("SessionEnd", false)],
            5,
            false,
        ),
        // `hooks` of ~/.gemini/settings.json: timeouts in milliseconds.
        Agent::Gemini => grouped(
            &[("SessionStart", false), ("BeforeAgent", false), ("BeforeTool", true), ("AfterTool", true), ("AfterAgent", false), ("SessionEnd", false)],
            5000,
            true,
        ),
        // ~/.copilot/hooks/*.json (VS Code agent mode and the Copilot CLI): PascalCase events,
        // Claude Code's groups; timeouts in seconds.
        Agent::Copilot => {
            let mut c = grouped(&[("SessionStart", false), ("UserPromptSubmit", false), ("PreToolUse", true), ("PostToolUse", true), ("Stop", false)], 5, false);
            c["version"] = json!(1);
            c
        }
        // ~/.cursor/hooks.json: flat entries; timeouts in seconds.
        Agent::Cursor => {
            let mut hooks = serde_json::Map::new();
            for e in ["sessionStart", "beforeSubmitPrompt", "preToolUse", "postToolUse", "postToolUseFailure", "stop", "sessionEnd"] {
                hooks.insert(e.into(), json!([{ "command": command, "timeout": 5 }]));
            }
            json!({ "version": 1, "hooks": hooks })
        }
    };
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// Hook settings for `.claude/settings.json` (project) or `~/.claude/settings.json` (all).
pub fn claude_code_config(binary: &str) -> String {
    let events = [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "PermissionRequest",
        "Notification",
        "SubagentStart",
        "SubagentStop",
        "Stop",
        "PreCompact",
        "SessionEnd",
    ];
    // Claude Code runs it through a shell: a HOME with spaces must stay one word.
    let command = format!("{} hook", crate::agents::shell_quote(binary));
    let mut hooks = serde_json::Map::new();
    for e in events {
        let needs_matcher = matches!(e, "PreToolUse" | "PostToolUse" | "PostToolUseFailure" | "PermissionRequest");
        let entry = if needs_matcher {
            serde_json::json!([{ "matcher": "*", "hooks": [{ "type": "command", "command": command, "timeout": 5 }] }])
        } else {
            serde_json::json!([{ "hooks": [{ "type": "command", "command": command, "timeout": 5 }] }])
        };
        hooks.insert(e.into(), entry);
    }
    serde_json::to_string_pretty(&serde_json::json!({ "hooks": hooks })).unwrap_or_default()
}

#[cfg(test)]
mod path_tests {
    #[test]
    fn browser_urls_become_the_checkouts_file() {
        let root = std::env::temp_dir().join(format!("glint-localpath-{}", std::process::id()));
        std::fs::create_dir_all(root.join("public/js")).unwrap();
        std::fs::write(root.join("public/js/rules.js"), "").unwrap();
        let r = Some(root.as_path());
        assert_eq!(super::local_path("http://127.0.0.1:8409/js/rules.js?v=1", r), "public/js/rules.js");
        assert_eq!(super::local_path(&root.join("public/js/rules.js").display().to_string(), r), "public/js/rules.js");
        assert_eq!(super::local_path("http://127.0.0.1:8409/js/gone.js", r), "http://127.0.0.1:8409/js/gone.js");
        assert_eq!(super::local_path("/elsewhere/a.py", r), "/elsewhere/a.py");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn blind_spot_is_told_once_and_only_for_a_failure() {
        use serde_json::json;
        let bash = |event: &str, out: &str, code: Option<i64>| {
            let mut r = json!({"stdout": out, "stderr": "", "interrupted": false});
            if let Some(c) = code {
                r["exit_code"] = json!(c);
            }
            json!({"hook_event_name": event, "tool_name": "Bash", "tool_response": r})
        };
        assert!(super::command_failed(&bash("PostToolUse", "[selftest] ok a\n[selftest] FAIL b: expected 0, got 3", None)));
        assert!(super::command_failed(&bash("PostToolUse", "===== 1 failed, 3 passed in 0.2s =====", None)));
        assert!(super::command_failed(&bash("PostToolUseFailure", "Error: connect ECONNREFUSED 127.0.0.1:5432", None)));
        assert!(!super::command_failed(&bash("PostToolUse", "4 passed in 0.1s", None)));
        assert!(!super::command_failed(&bash("PostToolUseFailure", "", Some(1))), "grep with no match");
        assert!(!super::command_failed(&bash("PostToolUse", "result: {\"ok\":true,\"error\":null}", Some(0))));
        assert!(super::BLIND.len() < 250);
        let dir = std::env::temp_dir().join(format!("glint-blind-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let turn = dir.join("s.last");
        assert!(super::first_blind(&turn, "clickburst"));
        assert!(!super::first_blind(&turn, "clickburst"));
        assert!(super::first_blind(&turn, "shop"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn failing_tests_and_handled_errors_say_so() {
        let ev = |v: serde_json::Value| serde_json::from_value::<glint_protocol::Envelope>(v).unwrap();
        let t = ev(serde_json::json!({"v": 1, "project": "app", "id": "01T", "ts": "2026-11-28T10:00:00Z", "run": "r", "kind": "core.exception",
            "payload": {"class": "AssertionError", "message": "assert 40 == 42", "frames": [{"file": "/app/cart.py", "line": 3}],
                "test": {"name": "tests/test_cart.py::test_total", "runner": "pytest", "file": "/app/tests/test_cart.py", "line": 9, "expected": 42, "actual": 40}},
            "meta": {"label": "test failed", "level": "error"}}));
        let line = super::list(&[(&t, None)], Some(std::path::Path::new("/app")));
        assert!(line.starts_with("- test tests/test_cart.py::test_total failed (expected 42, got 40): AssertionError: assert 40 == 42 at tests/test_cart.py:9"), "{line}");
        let h = ev(serde_json::json!({"v": 1, "project": "app", "id": "01H", "ts": "2026-11-28T10:00:00Z", "run": "r", "kind": "core.log",
            "payload": {"message": "payment failed"}, "meta": {"level": "error", "handled": true}}));
        assert!(super::list(&[(&h, None)], None).starts_with("- payment failed (caught and logged)"));
    }
}
