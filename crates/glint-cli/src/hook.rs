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

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use glint_protocol::Envelope;
use serde_json::{Value, json};

pub fn run(base: &str, agent: &str) -> Result<(), String> {
    let mut body = Vec::new();
    if std::io::stdin().read_to_end(&mut body).is_err() || body.is_empty() {
        return Ok(());
    }
    let base = base.trim_end_matches('/');
    let http = crate::client::builder()
        .timeout_connect(Duration::from_millis(300))
        .timeout(Duration::from_secs(1))
        .build();
    // Errors are deliberately ignored: a debugging aid must never block the agent.
    let _ = http.post(&format!("{base}/v1/hooks/{agent}")).set("Content-Type", "application/json").send_bytes(&body);
    if agent == "claude-code"
        && let Ok(hook) = serde_json::from_slice::<Value>(&body)
        && let Some(out) = context(&http, base, &hook)
    {
        println!("{out}");
    }
    Ok(())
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
        return settings.agent_context.then(|| after_command(http, base, hook)).flatten();
    }
    if event != "SessionStart" && event != "UserPromptSubmit" {
        return None;
    }
    let cwd = hook["cwd"].as_str()?;
    let session = hook["session_id"].as_str().unwrap_or("unknown");
    let project = glint_core::project::resolve(cwd).map(|r| r.project).or_else(|| glint_core::project::folder_name(cwd))?;
    let seen = state_file(session);
    let last_seen = seen.as_deref().and_then(read_mark);
    if !settings.agent_context && event == "UserPromptSubmit" {
        // Nothing to say, but the Stop guard counts from where this turn began.
        if let (Some(f), Some(id)) = (&seen, newest_id(http, base)) {
            write_mark(f, &id);
        }
        return None;
    }

    let mut url = format!("{base}/v1/events?project={}&level=error&limit={FETCH}", enc(&project));
    if event == "UserPromptSubmit"
        && let Some(id) = &last_seen
    {
        url.push_str(&format!("&after={}", enc(id)));
    }
    let got: Value = match http.get(&url).call() {
        Ok(r) => r.into_json().ok()?,
        // Not running: the agent should still learn what Glint is, and that it is off.
        Err(ureq::Error::Transport(_)) if event == "SessionStart" => {
            let text = format!(
                "{}\nGlint is not running right now (nothing answers at {base}), so nothing is being recorded and the \
                 glint_* MCP tools will fail until it runs. Start it: open the Glint app, or run `glintd` (`glint install --only service` \
                 keeps it running at login). `glint doctor` checks the setup.",
                intro(&project, false)
            );
            return Some(json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": text } }).to_string());
        }
        Err(_) => return None,
    };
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
        let mut t = intro(&project, true);
        if !fails.is_empty() {
            t.push_str(&format!("\nRecent failures in {project} (last 24 h):\n{}{more}", list(&listed)));
        }
        if let Some(f) = fragile_line(http, base, &project, cwd) {
            t.push_str(&f);
        }
        t
    } else {
        if fails.is_empty() || last_seen.is_none() {
            return None;
        }
        format!(
            "Glint recorded {}{} new failure{} in {project} since the last prompt (programs, not your tools):\n{}{more}\nglint_last_error gives the newest one's stack and values; glint_events id=<id> any of them.",
            if capped { "at least " } else { "" },
            fails.len(),
            if fails.len() == 1 { "" } else { "s" },
            list(&listed)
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
    let url = format!("{base}/v1/events?project={}&level=error&limit={FETCH}&after={}", enc(&project), enc(&mark));
    let got: Value = http.get(&url).call().ok()?.into_json().ok()?;
    let events: Vec<Envelope> = serde_json::from_value(got["events"].clone()).ok()?;
    if let Some(newest) = events.last() {
        write_mark(&own, &newest.id);
    }
    let here = Checkouts::new(cwd);
    let programs: Vec<&Envelope> = events.iter().filter(|e| e.origin.lang.as_deref() != Some("agent") && here.owns(e)).collect();
    if programs.is_empty() {
        // A command that ran clean: the Stop guard's evidence that an earlier failure is fixed
        // even when the passing run recorded nothing (a script that prints and exits).
        write_mark(&turn.with_extension("clean"), &chrono::Utc::now().to_rfc3339());
        return None;
    }
    let capped = events.len() >= FETCH;
    let ids: Vec<String> = programs.iter().rev().take(SHOWN).map(|e| e.id.clone()).collect();
    // Sharp: what failed and where, once per problem, then the one call that tells more. The
    // command's own output often hides it (a server's log, a bare 500, an exception caught and logged).
    let listed = grouped(&programs);
    let n = programs.iter().filter(|e| !covered(e, &programs)).count();
    // For the newest failure with a stack: where its function is called from.
    let code = listed.iter().rev().find(|(e, _)| e.payload["frames"].is_array()).map(|(e, _)| code_lines(http, base, &e.id, cwd)).unwrap_or_default();
    let text = format!(
        "Glint: a program in {project} failed while that command ran{}:\n{}{}{code}\n\
         Its output may not show this. Call glint_last_error for the stack, the values and what ran before it.",
        if n > 1 { format!(" ({}{n} failures)", if capped { "at least " } else { "" }) } else { String::new() },
        list(&listed),
        more_line(listed.len(), capped, &project, Some(&mark))
    );
    let code_n = code.matches('\n').count();
    record(http, base, session, &project, glint_core::agents::HOOK_CONTEXT, &ids, json!({ "event": event, "failures": programs.len(), "code_lines": code_n }));
    Some(json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": text } }).to_string())
}

/// What the code index says about failure `id` (its callers, where a value came from), as
/// `\n`-prefixed lines; empty when it has nothing or is still indexing. glintd waits at most
/// 300 ms for a first index, so the report stays quick.
fn code_lines(http: &ureq::Agent, base: &str, id: &str, cwd: &str) -> String {
    let url = format!("{base}/v1/graph/failure?id={}&root={}&wait_ms=300", enc(id), enc(cwd));
    let Some(r) = http.get(&url).call().ok().and_then(|r| r.into_json::<Value>().ok()) else { return String::new() };
    r["lines"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|l| format!("\n{l}")).collect()
}

/// One line naming the project's most fragile files, only when one of its top three failed at
/// runtime: quiet otherwise, and never waits for an index (before the first one is built, the
/// recorded failures rank the files alone).
fn fragile_line(http: &ureq::Agent, base: &str, project: &str, cwd: &str) -> Option<String> {
    let url = format!("{base}/v1/fragile?project={}&root={}&limit=3&cached=1", enc(project), enc(cwd));
    // While a fresh checkout is still being indexed the ranking stands on the recorded failures
    // alone, which is what this line is about.
    let r: Value = http.get(&url).call().ok()?.into_json().ok()?;
    let spots = r["spots"].as_array()?;
    if !spots.iter().any(|s| s["broke_here"].as_u64().unwrap_or(0) > 0) {
        return None;
    }
    let named: Vec<String> = spots
        .iter()
        .map(|s| {
            let mut why = Vec::new();
            match s["failures"].as_u64().unwrap_or(0) {
                0 => {}
                1 => why.push("failed once".to_owned()),
                n => why.push(format!("failed {n}×")),
            }
            if s["tested"] == false {
                why.push("no test".into());
            }
            let path = s["path"].as_str().unwrap_or("?");
            if why.is_empty() { path.to_owned() } else { format!("{path} ({})", why.join(", ")) }
        })
        .collect();
    Some(format!("\nMost fragile files here: {}. glint_fragile says why before you change them.", named.join(", ")))
}

/// What a session learns at its start, whether or not Glint is running. Offline, it says what Glint
/// records when it runs, so the next sentence (that it is not running) does not contradict it.
fn intro(project: &str, running: bool) -> String {
    let records = if running { "records" } else { "records, while it runs," };
    format!(
        "Glint (MCP server `glint`) {records} what programs in project `{project}` do: exceptions with their stack and \
         values, logs, SQL, HTTP calls. When a program, check or test fails, call glint_last_error before reading the \
         code; to see a value at runtime, add glint(value) (no import in PHP, Python and Node) and read it with glint_wait_for."
    )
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
    let url = format!("{base}/v1/events?project={}&level=error&limit={FETCH}&after={}", enc(&project), enc(&mark));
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
        list(&fails),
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
    let body = json!({ "agent": "claude-code", "session": session, "project": project, "action": action, "events": ids, "detail": detail });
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
            .args(["status", "--porcelain", "-z", "--untracked-files=all"])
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

/// The newest few failures, one line each, with a note when there is one.
fn list(fails: &[(&Envelope, Option<String>)]) -> String {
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
                what = format!("{what}, logged as \"{}\"", log.chars().take(120).collect::<String>());
            }
            let (file, line) = throw_site(e);
            let at = file.map(|f| format!(" at {f}{}", line.map(|l| format!(":{l}")).unwrap_or_default())).unwrap_or_default();
            let note = note.as_deref().map(|n| format!("; {n}")).unwrap_or_default();
            format!("- {}{at} ({}, id {}{note})", what.chars().take(200).collect::<String>(), e.ts.format("%H:%M:%S"), e.id)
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
