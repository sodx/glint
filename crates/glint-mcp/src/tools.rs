//! The tools. Each returns plain text written for an agent: compact first, details on request.

use std::time::Duration;

use glint_core::{Hub, Query, Resolution};
use glint_protocol::{IncomingEnvelope, Level, Meta, Origin, is_valid_kind};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::project::{clip, frame, line, summary};

const EVENTS_DEFAULT: usize = 30;
const EVENTS_MAX: usize = 200;
const EVENT_CHARS_DEFAULT: usize = 6000;
const WAIT_DEFAULT_S: u64 = 30;
const WAIT_MAX_S: u64 = 120;
const WAIT_LOOKBACK_DEFAULT_S: u64 = 10;
const WAIT_LOOKBACK_MAX_S: u64 = 3600;
const PROJECT_HELP: &str = "Default: this agent's project; \"*\" for all.";

/// What the connection knows about the calling agent.
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    /// The project the agent works in, when known.
    pub project: Option<String>,
    /// How that is known, for the reply's first line.
    pub source: Option<String>,
    /// The agent's workspace folder, when its client said (MCP roots).
    pub root: Option<String>,
}

/// Which events a call reads.
enum Scope {
    One { project: String, why: String },
    All { why: String },
    /// Several projects have events and nothing says which one the agent means: the text says
    /// so and lists them, instead of mixing their events.
    Unknown(String),
}

impl Scope {
    fn project(&self) -> Option<String> {
        match self {
            Scope::One { project, .. } => Some(project.clone()),
            _ => None,
        }
    }

    /// The first line of a reply: which project it covers and why.
    fn head(&self) -> String {
        match self {
            Scope::One { project, why } => format!("Project: {project} ({why})\n"),
            Scope::All { why } => format!("Project: all ({why})\n"),
            Scope::Unknown(_) => String::new(),
        }
    }
}

/// The project a call reads: its `project` argument, else the agent's own, else the only project
/// with events. With several and no way to tell, [`Scope::Unknown`].
async fn scope(hub: &Hub, arg: Option<String>, ctx: &Ctx) -> Result<Scope, String> {
    match arg.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some("*" | "all") => return Ok(Scope::All { why: "as asked".into() }),
        Some(p) => return Ok(Scope::One { project: p.to_owned(), why: "as asked".into() }),
        None => {}
    }
    if let Some(p) = &ctx.project {
        return Ok(Scope::One { project: p.clone(), why: ctx.source.clone().unwrap_or_else(|| "this agent's project".into()) });
    }
    let projects = recent_projects(hub).await?;
    Ok(match projects.as_slice() {
        [] => Scope::All { why: "no events recorded yet".into() },
        [only] => Scope::One { project: only.name.clone(), why: "the only project with events; the agent did not name one".into() },
        many => {
            let mut t = String::from(
                "Glint does not know which project this agent works in (the connection did not say), and it has events \
                 from several. Call again with project=<name> (the session's Glint note names it), or project=\"*\" \
                 for all of them.\nRecent projects (last activity · runs · open problems):\n",
            );
            for p in many {
                t.push_str(&format!("- {} · {} · {} · {}\n", p.name, p.last.get(..19).unwrap_or(&p.last), p.runs, p.errors));
            }
            Scope::Unknown(t)
        }
    })
}

struct ProjectSeen {
    name: String,
    last: String,
    runs: usize,
    errors: u64,
}

/// Projects with program runs, newest first, at most ten (not agent-only or system ones).
async fn recent_projects(hub: &Hub) -> Result<Vec<ProjectSeen>, String> {
    let c = hub.catalog().await.map_err(store_err)?;
    Ok(c.projects
        .iter()
        .filter(|p| !matches!(p.kind, "agent" | "system") && !p.hidden)
        .take(10)
        .map(|p| ProjectSeen { name: p.project.clone(), last: p.last.clone(), runs: p.runs as usize, errors: p.problems })
        .collect())
}

pub fn definitions() -> Value {
    let filter = json!({
        "project": { "type": "string", "description": PROJECT_HELP },
        "run": { "type": "string" },
        "kind": { "type": "string", "description": "e.g. core.exception, sql.*" },
        "level": { "type": "string", "enum": ["trace", "debug", "info", "warn", "error", "fatal"], "description": "Minimum." },
        "q": { "type": "string", "description": "Full-text search." }
    });
    let with = |extra: Value| {
        let mut props = filter.clone();
        if let (Some(p), Some(e)) = (props.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                p.insert(k.clone(), v.clone());
            }
        }
        props
    };
    json!([
        {
            "name": "glint_last_error",
            "title": "Last error",
            "description": "Call this after a program you ran failed, crashed or answered an error, or when a Glint hook named a failure: the newest failure's stack, its values, what ran before; failed tests too. Not an agent's own failed tool call. action=test: a regression test to paste (id=, run=; the project's runner unless runner=).",
            "inputSchema": { "type": "object", "properties": {
                "project": { "type": "string", "description": PROJECT_HELP },
                "context": { "type": "integer", "minimum": 0, "maximum": 100, "default": 20, "description": "Earlier events of the run to include." },
                "action": { "enum": ["test"] }
            }},
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "glint_problems",
            "title": "Problems",
            "description": "Call this to see what keeps failing in this project, including errors logged through Python logging, Laravel's Log or console.error: failures grouped by signature, one line each with how many times, in how many runs, where, and the newest id (pass it to glint_events id=).",
            "inputSchema": { "type": "object", "properties": {
                "project": { "type": "string", "description": PROJECT_HELP },
                "kind": { "type": "string", "enum": ["failures", "findings"], "description": "findings: N+1, slow SQL, slower runs, flaky." },
                "days": { "type": "integer", "minimum": 0, "default": 7, "description": "0: all kept." },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
            }},
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "glint_events",
            "title": "Events",
            "description": "Call this to see what a program actually did (values, logs, SQL, exceptions, HTTP calls), one line per event, oldest first; with id=<event id>, that one event in full (payload, origin, meta). Page with after=/before= an id.",
            "inputSchema": { "type": "object", "properties": with(json!({
                "id": { "type": "string", "description": "One event in full." },
                "max_chars": { "type": "integer", "minimum": 200, "maximum": 100000, "default": EVENT_CHARS_DEFAULT },
                "after": { "type": "string" },
                "before": { "type": "string" },
                "limit": { "type": "integer", "minimum": 1, "maximum": EVENTS_MAX, "default": EVENTS_DEFAULT }
            }))},
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "glint_runs",
            "title": "Recent runs",
            "description": "Call this to find runs (requests, jobs, scripts, tests, pages) and their failures, newest first; pass a run to glint_events run=. diff=<run>: what changed since its last passing run. run= action=curl|replay: resend it here (ask first; confirm=true unless GET; fill={NAME:value} for redacted).",
            "inputSchema": { "type": "object", "properties": {
                "project": { "type": "string", "description": PROJECT_HELP },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 15 },
                "diff": { "type": "string" },
                "base": { "type": "string" },
                "action": { "enum": ["curl", "replay"] },
                "run": { "type": "string" }
            }}
        },
        {
            "name": "glint_wait_for",
            "title": "Wait for what a program did",
            "description": "Call this right after you run a program (or ask the user to) to read what it did: the newest matching event from the last lookback_s seconds, else the next to arrive. With expect=[...]: wait until every expectation holds and no program failed, then PASS or FAIL with event ids.",
            "inputSchema": { "type": "object", "properties": with(json!({
                "expect": { "type": "array", "items": { "type": "string" }, "description": "Expectations, each space-separated terms one event must meet: label:cart, kind:sql.*, text:refund, payload.value.total>0 (= != > >= < <=), has:payload.value.email, count>=2. E.g. [\"label:cart payload.value.total>0\", \"kind:sql.query text:insert\"]." },
                "ordered": { "type": "boolean", "default": true },
                "no_errors": { "type": "boolean", "default": true },
                "after": { "type": "string", "description": "Instead of lookback_s: events after this id." },
                "lookback_s": { "type": "integer", "minimum": 0, "maximum": WAIT_LOOKBACK_MAX_S, "description": "Default 10, with expect 30; 0: only new events." },
                "timeout_s": { "type": "integer", "minimum": 1, "maximum": WAIT_MAX_S, "default": WAIT_DEFAULT_S }
            }))},
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "glint_callers",
            "title": "Callers and callees",
            "description": "Call this when a failure's cause may sit in a caller, or before changing a function: who calls it and what it calls, a few hops out (tree-sitter call graph), with the runtime failures Glint saw in each; for file=, its imports, dependents and functions.",
            "inputSchema": { "type": "object", "properties": {
                "project": { "type": "string", "description": PROJECT_HELP },
                "symbol": { "type": "string", "description": "A function or class: fee_for, Pricing.fee_for, Hub::submit." },
                "file": { "type": "string", "description": "Relative to the repository." },
                "depth": { "type": "integer", "minimum": 1, "maximum": 3, "default": 1 }
            }},
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "glint_fragile",
            "title": "Fragile code map",
            "description": "Call this before changing unfamiliar code or to choose what to test: files ranked by runtime failures, slow queries, churn, use and missing tests; path=<file>: its weak functions and failing events. tree=true: all files as a tree, fragile ones marked.",
            "inputSchema": { "type": "object", "properties": {
                "project": { "type": "string", "description": PROJECT_HELP },
                "path": { "type": "string", "description": "A file or folder, relative to the repository." },
                "tree": { "type": "boolean", "default": false },
                "limit": { "type": "integer", "minimum": 1, "maximum": 50, "default": 10 }
            }},
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "glint_pauses",
            "title": "Paused programs",
            "description": "Call this when a program is waiting at a glint pause() call: without id, the paused programs; with id, continue it (optionally with value=<JSON> that pause() returns) or stop=true.",
            "inputSchema": { "type": "object", "properties": {
                "id": { "type": "string" },
                "value": {},
                "stop": { "type": "boolean", "default": false }
            }},
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        },
        {
            "name": "glint_show",
            "title": "Show the human",
            "description": "Call this to put findings in front of the human in Glint: format+content posts markdown, a mermaid diagram, text or JSON to their feed; id+note attaches a note to an event; clear=true clears their live view and returns a cursor for glint_events after=.",
            "inputSchema": { "type": "object", "properties": {
                "format": { "type": "string", "enum": ["markdown", "mermaid", "text", "json"] },
                "content": { "type": "string" },
                "label": { "type": "string" },
                "id": { "type": "string" },
                "note": { "type": "string", "maxLength": 2000 },
                "color": { "type": "string", "enum": ["gray", "green", "orange", "red", "blue", "purple"] },
                "clear": { "type": "boolean", "default": false },
                "project": { "type": "string" }
            }},
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        },
        {
            "name": "glint_llm",
            "title": "LLM calls and evals",
            "description": "Call this to debug an app's LLM calls: action=calls (default) lists them with model, tokens, latency and cost; candidates finds failed, cut-off or annotated ones; add saves ids to an eval dataset; datasets lists datasets or one dataset's cases; export gives a dataset as JSONL.",
            "inputSchema": { "type": "object", "properties": {
                "action": { "type": "string", "enum": ["calls", "candidates", "add", "datasets", "export"], "default": "calls" },
                "project": { "type": "string", "description": PROJECT_HELP },
                "model": { "type": "string", "description": "calls: model name contains." },
                "q": { "type": "string", "description": "calls: full-text search." },
                "ids": { "type": "array", "items": { "type": "string" }, "description": "add: llm.call event ids." },
                "dataset": { "type": "string", "description": "letters, digits, - _ ." },
                "label": { "type": "string", "enum": ["fail", "pass", "unlabeled"], "description": "add: is the recorded answer wrong (fail) or right (pass)" },
                "note": { "type": "string", "description": "add: what a good answer must do." },
                "max_chars": { "type": "integer", "minimum": 500, "maximum": 100000, "default": 20000 },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
            }},
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true }
        }
    ])
}

#[derive(Deserialize, Default)]
struct Filter {
    project: Option<String>,
    run: Option<String>,
    kind: Option<String>,
    level: Option<Level>,
    q: Option<String>,
    after: Option<String>,
    before: Option<String>,
    limit: Option<usize>,
}

impl Filter {
    fn query(self, default_limit: usize, max: usize) -> Query {
        Query {
            project: self.project.filter(|s| !s.is_empty()),
            run: self.run.filter(|s| !s.is_empty()),
            kind: self.kind.filter(|s| !s.is_empty()),
            level: self.level,
            q: self.q.filter(|s| !s.is_empty()),
            after: self.after.filter(|s| !s.is_empty()),
            before: self.before.filter(|s| !s.is_empty()),
            limit: Some(self.limit.unwrap_or(default_limit).clamp(1, max)),
            ..Query::default()
        }
    }
}

fn args<T: for<'de> Deserialize<'de>>(v: Value) -> Result<T, String> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| format!("invalid arguments: {e}"))
}

pub async fn call(hub: &Hub, name: &str, a: Value, ctx: &Ctx) -> Result<String, String> {
    match name {
        "glint_last_error" if a.get("action").and_then(Value::as_str) == Some("test") => test_from_failure(hub, a, ctx).await,
        "glint_last_error" => last_error(hub, args(a)?, ctx).await,
        "glint_problems" => problems(hub, args(a)?, ctx).await,
        "glint_events" if a.get("id").and_then(Value::as_str).is_some_and(|i| !i.is_empty()) => event(hub, args(a)?).await,
        "glint_events" => events(hub, args(a)?, ctx).await,
        "glint_runs" if matches!(a.get("action").and_then(Value::as_str), Some("curl" | "replay")) => replay_run(hub, a, ctx).await,
        "glint_runs" => runs(hub, args(a)?, ctx).await,
        "glint_wait_for" if a.get("expect").is_some_and(|x| !x.is_null()) => expect(hub, args(a)?, ctx).await,
        "glint_wait_for" => wait_for(hub, a, ctx).await,
        "glint_callers" => callers(hub, args(a)?, ctx).await,
        "glint_fragile" if a.get("tree").and_then(Value::as_bool) == Some(true) => code_map(hub, args(a)?, ctx).await,
        "glint_fragile" => fragile(hub, args(a)?, ctx).await,
        "glint_pauses" if a.get("id").and_then(Value::as_str).is_some_and(|i| !i.is_empty()) => resume(hub, args(a)?).await,
        "glint_pauses" => Ok(pauses(hub)),
        "glint_show" => show_any(hub, a, ctx).await,
        "glint_llm" => llm(hub, a, ctx).await,
        // The names before the list was folded (0.1.9 and earlier): not listed, still answered,
        // so a client with a cached tool list or a permission rule naming them keeps working.
        "glint_event" => event(hub, args(a)?).await,
        "glint_expect" => expect(hub, args(a)?, ctx).await,
        "glint_resume" => resume(hub, args(a)?).await,
        "glint_annotate" => annotate(hub, args(a)?).await,
        "glint_clear" => clear(hub, args(a)?, ctx).await,
        "glint_code_map" => code_map(hub, args(a)?, ctx).await,
        "glint_llm_calls" => llm_calls(hub, args(a)?, ctx).await,
        "glint_eval_candidates" => eval_candidates(hub, args(a)?, ctx).await,
        "glint_eval_add" => eval_add(hub, args(a)?).await,
        "glint_eval_list" => eval_list(hub, args(a)?).await,
        "glint_eval_export" => eval_export(hub, args(a)?).await,
        other => Err(format!("unknown tool `{other}`")),
    }
}

/// `glint_show`: a note on an event (id + note), a cleared view (clear), or content in the feed.
async fn show_any(hub: &Hub, a: Value, ctx: &Ctx) -> Result<String, String> {
    if a.get("clear").and_then(Value::as_bool) == Some(true) {
        return clear(hub, args(a)?, ctx).await;
    }
    if a.get("id").and_then(Value::as_str).is_some_and(|i| !i.is_empty()) {
        if a.get("note").and_then(Value::as_str).is_none() {
            return Err("id annotates an event: pass note=<text> too".into());
        }
        return annotate(hub, args(a)?).await;
    }
    if a.get("format").is_none() || a.get("content").is_none() {
        return Err("pass format and content to show something, id and note to annotate an event, or clear=true".into());
    }
    show(hub, args(a)?, ctx).await
}

/// `glint_llm`: one tool for LLM calls and the eval datasets made from them.
async fn llm(hub: &Hub, a: Value, ctx: &Ctx) -> Result<String, String> {
    match a.get("action").and_then(Value::as_str).unwrap_or("calls") {
        "calls" => llm_calls(hub, args(a)?, ctx).await,
        "candidates" => eval_candidates(hub, args(a)?, ctx).await,
        "add" => eval_add(hub, args(a)?).await,
        "datasets" | "list" => eval_list(hub, args(a)?).await,
        "export" => eval_export(hub, args(a)?).await,
        other => Err(format!("unknown action `{other}`: calls, candidates, add, datasets or export")),
    }
}

fn store_err(e: impl std::fmt::Display) -> String {
    format!("Glint store error: {e}")
}

#[derive(Deserialize)]
struct RunsArgs {
    project: Option<String>,
    limit: Option<usize>,
    diff: Option<String>,
    base: Option<String>,
}

/// Items a diff lists for an agent; the rest are counted.
const DIFF_ITEMS: usize = 12;

async fn runs(hub: &Hub, a: RunsArgs, ctx: &Ctx) -> Result<String, String> {
    if let Some(run) = a.diff.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        // The run names its project; an explicit project narrows two runs of one name.
        let project = a.project.as_deref().map(str::trim).filter(|p| !p.is_empty() && *p != "*" && *p != "all").map(str::to_owned);
        let base = a.base.as_deref().map(str::trim).filter(|b| !b.is_empty()).map(str::to_owned);
        return match hub.run_diff(run.to_owned(), base, project).await.map_err(store_err)? {
            Some(d) => Ok(d.text(DIFF_ITEMS)),
            None => Ok(format!("No run {run} (glint_runs lists them).")),
        };
    }
    // Every row names its project, so an unknown one lists them all, saying so.
    let (project, head) = match scope(hub, a.project, ctx).await? {
        Scope::Unknown(_) => (None, "Project: all (this agent's project is unknown; pass project=<name> to narrow)\n".to_owned()),
        s => (s.project(), s.head()),
    };
    let runs = hub.runs_of(project, Some(false), a.limit.unwrap_or(15).clamp(1, 100)).await.map_err(store_err)?;
    if runs.is_empty() {
        // The usual reason on a PHP site: php-fpm started before setup and never loaded Glint.
        let fpm = glint_env::stale::say(&glint_env::stale::find()).map(|s| format!(" Programs {s}.")).unwrap_or_default();
        return Ok(format!("{head}No runs recorded yet.{fpm}"));
    }
    let mut out = format!("{head}run · kind · project · last activity · events · failures · last event id\n");
    for r in runs {
        out.push_str(&format!(
            "{} · {} · {} · {} · {} · {} · {}\n",
            r.run,
            r.kind,
            r.project,
            r.last.get(..19).unwrap_or(&r.last),
            r.events,
            r.errors,
            r.last_id
        ));
    }
    Ok(out)
}

async fn events(hub: &Hub, mut f: Filter, ctx: &Ctx) -> Result<String, String> {
    let s = scope(hub, f.project.take(), ctx).await?;
    if let Scope::Unknown(t) = s {
        return Ok(t);
    }
    f.project = s.project();
    let head = s.head();
    let q = f.query(EVENTS_DEFAULT, EVENTS_MAX);
    let limit = q.limit();
    let got = hub.query(q).await.map_err(store_err)?;
    if got.is_empty() {
        return Ok(format!("{head}No matching events."));
    }
    let mut out = head;
    for e in &got {
        out.push_str(&line(e));
        out.push('\n');
    }
    if got.len() == limit {
        out.push_str(&format!(
            "(limit reached: pass before={} for older events)\n",
            got[0].id
        ));
    }
    if let Some(last) = got.last() {
        out.push_str(&format!("(newest id: {} — pass after= this to see only newer events)\n", last.id));
    }
    Ok(out)
}

#[derive(Deserialize)]
struct EventArgs {
    id: String,
    max_chars: Option<usize>,
}

async fn event(hub: &Hub, a: EventArgs) -> Result<String, String> {
    let e = hub.get(a.id.clone()).await.map_err(store_err)?.ok_or(format!("No event with id {}", a.id))?;
    let text = serde_json::to_string_pretty(&e).map_err(|e| e.to_string())?;
    let max = a.max_chars.unwrap_or(EVENT_CHARS_DEFAULT).clamp(200, 100_000);
    Ok(if text.chars().count() > max {
        format!("{}\n… (truncated at {max} chars; raise max_chars for more)", text.chars().take(max).collect::<String>())
    } else {
        text
    })
}

#[derive(Deserialize)]
struct LastErrorArgs {
    project: Option<String>,
    context: Option<usize>,
}

/// `glint_last_error action=test`: a regression test for the newest failure (or `id`, or `run`).
async fn test_from_failure(hub: &Hub, a: Value, ctx: &Ctx) -> Result<String, String> {
    let mut ask: crate::testgen::Ask = serde_json::from_value(a.clone()).map_err(|e| format!("invalid arguments: {e}"))?;
    if ask.id.is_none() && ask.run.is_none() {
        let s = scope(hub, ask.project.take(), ctx).await?;
        if let Scope::Unknown(t) = s {
            return Ok(t);
        }
        let q = Query { project: s.project(), failures: true, limit: Some(1), ..Query::default() };
        let e = hub.query(q).await.map_err(store_err)?.pop().ok_or("No program failures recorded to write a test for.")?;
        ask.id = Some(e.id);
    }
    let g = crate::testgen::generate(hub, &ask).await?;
    let why = g.decided.as_ref().map(|d| format!(" (runner: {}; runner= for another)", d.why)).unwrap_or_default();
    Ok(format!(
        "{} test ({}) for run {}{why}; suggested file {}. Glint did not write it: paste it into the project if the user wants it.\n\n{}",
        g.runner, g.what, g.run, g.filename, g.code
    ))
}

/// `glint_runs action=curl|replay run=…`.
async fn replay_run(hub: &Hub, a: Value, ctx: &Ctx) -> Result<String, String> {
    let run = a.get("run").and_then(Value::as_str).filter(|r| !r.is_empty()).ok_or("pass run=<run name> (from glint_runs)")?;
    let project = match a.get("project").and_then(Value::as_str) {
        Some("*") => None,
        Some(p) if !p.is_empty() => Some(p.to_owned()),
        _ => ctx.project.clone(),
    };
    let r = match crate::replay::find(hub, run, project.clone()).await {
        Err(_) if project.is_some() => crate::replay::find(hub, run, None).await?,
        other => other?,
    };
    if a.get("action").and_then(Value::as_str) == Some("curl") {
        return Ok(crate::replay::curl(&r));
    }
    let o: crate::replay::Options = serde_json::from_value(a.clone()).map_err(|e| format!("invalid arguments: {e}"))?;
    match crate::replay::replay(hub, &r, &o).await {
        Ok(d) => Ok(format!(
            "Replayed {} {} → {} in {} ms as run {} (glint_events run={} shows what the app did).\n{}{}",
            r.method,
            r.path(),
            d.status,
            d.duration_ms,
            d.run,
            d.run,
            clip(&d.body, 600),
            if d.body_truncated { " …" } else { "" }
        )),
        Err(refusal) => Err(refusal.message().to_owned()),
    }
}

/// Where a failure the agent expects may be instead, when its project has no open one: a failure
/// a passing test run counted as expected (a test command whose shell looked green), or a recent
/// failure in another project (a container or tool that names its project differently).
async fn none_here(hub: &Hub, s: &Scope) -> String {
    let recent = |e: &glint_protocol::Envelope, mins: i64| chrono::Utc::now().signed_duration_since(e.ts) < chrono::Duration::minutes(mins);
    let ago = |e: &glint_protocol::Envelope| (chrono::Utc::now().signed_duration_since(e.ts).num_seconds() / 60).max(0);
    let mut out = String::new();
    let q = Query { project: s.project(), failures: true, expected: Some(true), limit: Some(1), ..Query::default() };
    if let Some(e) = hub.query(q).await.ok().and_then(|mut v| v.pop()).filter(|e| recent(e, 120)) {
        out.push_str(&format!(
            "\nA failure {} min ago was counted as expected because the test command around it passed: {} (id={}, run {}). glint_events id={} shows it.",
            ago(&e),
            glint_core::grouping::title(&e),
            e.id,
            e.run,
            e.id
        ));
    }
    if let Some(p) = s.project() {
        let q = Query { failures: true, limit: Some(1), ..Query::default() };
        if let Some(e) = hub.query(q).await.ok().and_then(|mut v| v.pop()).filter(|e| e.project != p && recent(e, 30)) {
            out.push_str(&format!("\nNewest failure is in project {} ({} min ago): {}. Call again with project=\"{}\" if that is this code.", e.project, ago(&e), glint_core::grouping::title(&e), e.project));
        }
    }
    out
}

async fn last_error(hub: &Hub, a: LastErrorArgs, ctx: &Ctx) -> Result<String, String> {
    let s = scope(hub, a.project, ctx).await?;
    if let Scope::Unknown(t) = s {
        return Ok(t);
    }
    let q = Query { project: s.project(), failures: true, limit: Some(1), ..Query::default() };
    let Some(e) = hub.query(q).await.map_err(store_err)?.pop() else {
        return Ok(format!("{}No program failures recorded (coding agents' own tool errors are not counted).{}", s.head(), none_here(hub, &s).await));
    };
    let mut out = s.head();
    out.push_str(&format!(
        "Last error {} at {} — run {} (project {})\n",
        e.id,
        e.ts.format("%Y-%m-%d %H:%M:%S%.3f"),
        e.run,
        e.project
    ));
    if let Some(f) = &e.origin.file {
        out.push_str(&format!("reported at {f}{}\n", e.origin.line.map(|l| format!(":{l}")).unwrap_or_default()));
    }
    let sig = glint_core::grouping::signature(&e);
    let same = glint_core::ProblemFilter { signature: Some(sig), limit: 1, ..Default::default() };
    if let Some(p) = hub.problems(Some(e.project.clone()), same).await.map_err(store_err)?.first().filter(|p| p.count > 1) {
        out.push_str(&format!(
            "the same problem happened {} times in {} runs since {} (glint_problems lists the others)\n",
            p.count,
            p.runs,
            p.first.get(..19).unwrap_or(&p.first)
        ));
    }
    let p = &e.payload;
    if e.kind == "core.exception" {
        out.push_str(&format!(
            "{}: {}\n",
            p.get("class").and_then(Value::as_str).unwrap_or("Exception"),
            p.get("message").and_then(Value::as_str).unwrap_or("")
        ));
        if let Some(t) = test_line(p) {
            out.push_str(&t);
            out.push('\n');
        }
        if e.meta.extra.get("handled") == Some(&Value::Bool(true)) {
            out.push_str("caught and logged by the program, which went on (not a crash)\n");
        }
        // What the failing frame and its caller held (frames[].vars), before the stack.
        if let Some(v) = glint_core::values::line(&e) {
            out.push_str(&format!("values {v}\n"));
        }
        let frames = p.get("frames").and_then(Value::as_array).cloned().unwrap_or_default();
        for f in frames.iter().take(15) {
            out.push_str(&format!("  at {}\n", frame(f)));
        }
        if frames.len() > 15 {
            out.push_str(&format!("  … {} more frames\n", frames.len() - 15));
        }
        let mut cause = p.get("cause");
        while let Some(c) = cause.filter(|c| c.is_object()) {
            out.push_str(&format!(
                "caused by {}: {}\n",
                c.get("class").and_then(Value::as_str).unwrap_or("?"),
                c.get("message").and_then(Value::as_str).unwrap_or("")
            ));
            cause = c.get("cause");
        }
        // What the code index knows about the failing function: its callers, and what they pass
        // for a parameter the failing line uses. Waits at most half a second for a first index.
        let code = glint_index::at::at_failure(&e, ctx.root.as_deref(), std::time::Duration::from_millis(500)).await;
        for l in &code.lines {
            out.push_str(l);
            out.push('\n');
        }
    } else {
        out.push_str(&format!("{}: {}\n", e.kind, clip(&summary(&e), 2000)));
    }
    // What the same request, test or script did differently when it last passed: one line.
    if let Ok(Some(d)) = hub.run_diff(e.run.clone(), None, Some(e.project.clone())).await
        && let (Some(b), Some(h)) = (&d.base, &d.headline)
    {
        let rel = if d.base_is == Some("after") { "the next passing run" } else { "the last passing run" };
        out.push_str(&format!("differs from {rel} ({}): {h}; glint_runs diff={} has all\n", b.run, e.run));
    }
    let n = a.context.unwrap_or(20).min(100);
    if n > 0 {
        // Same run and project: two programs may both use the default run name.
        let q = Query { project: Some(e.project.clone()), run: Some(e.run.clone()), before: Some(e.id.clone()), limit: Some(n), ..Query::default() };
        let before = hub.query(q).await.map_err(store_err)?;
        if !before.is_empty() {
            out.push_str(&format!("\nWhat happened before it in this run ({} events):\n", before.len()));
            for b in &before {
                out.push_str(&line(b));
                out.push('\n');
            }
        }
    }
    out.push_str(&format!("\nFull payload: glint_events id={}\n", e.id));
    Ok(out)
}

#[derive(Deserialize)]
struct ProblemsArgs {
    project: Option<String>,
    days: Option<i64>,
    limit: Option<usize>,
    kind: Option<String>,
}

async fn problems(hub: &Hub, a: ProblemsArgs, ctx: &Ctx) -> Result<String, String> {
    let s = scope(hub, a.project, ctx).await?;
    if let Scope::Unknown(t) = s {
        return Ok(t);
    }
    if a.kind.as_deref() == Some("findings") {
        let Some(p) = s.project() else {
            return Ok(format!("{}Findings are per project: pass project=<name>.", s.head()));
        };
        let list = hub.findings(p).await.map_err(store_err)?;
        let mut out = s.head();
        if list.is_empty() {
            out.push_str("No findings in the last 7 days (N+1 queries, slow SQL, slower runs, flaky tests or requests).");
            return Ok(out);
        }
        out.push_str("Findings, last 7 days, newest first (nothing failed; worth a look):\n");
        for f in list.iter().take(a.limit.unwrap_or(20).clamp(1, 100)) {
            out.push_str(&format!("- {}\n", clip(&f.line(), 300)));
        }
        return Ok(out);
    }
    let days = a.days.unwrap_or(glint_core::grouping::OPEN_DAYS).max(0);
    let f = glint_core::ProblemFilter {
        since: (days > 0).then(|| chrono::Utc::now() - chrono::Duration::days(days)),
        limit: a.limit.unwrap_or(20).clamp(1, 100),
        ..Default::default()
    };
    let expected = glint_core::ProblemFilter { expected: true, limit: 5, ..f.clone() };
    let list = hub.problems(s.project(), f).await.map_err(store_err)?;
    let mut out = s.head();
    let window = if days > 0 { format!("in the last {days} days") } else { "kept".to_owned() };
    let tail = expected_in_tests(hub, s.project(), expected).await;
    if list.is_empty() {
        out.push_str(&format!("No problems {window}.{tail}"));
        return Ok(out);
    }
    out.push_str(&format!("Problems {window}, newest first (title · times · runs · first seen · last seen · where · newest id):\n"));
    for p in &list {
        let at = p.file.as_deref().map(|f| format!("{f}{}", p.line.map(|l| format!(":{l}")).unwrap_or_default())).unwrap_or_else(|| "-".into());
        let project = if s.project().is_none() { format!(" [{}]", p.project) } else { String::new() };
        out.push_str(&format!(
            "- {}{project} · {}× · {} run{} · {} · {} · {at} · {}\n",
            clip(&p.title, 200),
            p.count,
            p.runs,
            if p.runs == 1 { "" } else { "s" },
            p.first.get(..19).unwrap_or(&p.first),
            p.last.get(..19).unwrap_or(&p.last),
            p.last_id
        ));
    }
    out.push_str(tail.trim_start_matches('\n'));
    Ok(out)
}

/// Failures recorded inside passing test runs (a mock answering 500, a stub that throws on
/// purpose): left out of the problems, named after them in a few lines, `new` when no earlier
/// passing test run had that signature.
async fn expected_in_tests(hub: &Hub, project: Option<String>, f: glint_core::ProblemFilter) -> String {
    let Ok(list) = hub.problems(project.clone(), f).await else { return String::new() };
    if list.is_empty() {
        return String::new();
    }
    let runs = hub.test_runs(project, glint_core::TestRunFilter { limit: 50, ..Default::default() }).await.unwrap_or_default();
    let new: std::collections::HashSet<&str> = runs.iter().flat_map(|t| &t.failures).filter(|x| x.new).map(|x| x.signature.as_str()).collect();
    let mut out = String::from("\nExpected in passing test runs (left out above):\n");
    for p in &list {
        let at = p.file.as_deref().map(|f| format!(" · {f}{}", p.line.map(|l| format!(":{l}")).unwrap_or_default())).unwrap_or_default();
        let tag = if new.contains(p.signature.as_str()) { " · NEW: no earlier passing run had it" } else { "" };
        out.push_str(&format!("- {} · {}×{at} · {}{tag}\n", clip(&p.title, 160), p.count, p.last_id));
    }
    out
}

async fn wait_for(hub: &Hub, a: Value, ctx: &Ctx) -> Result<String, String> {
    let timeout = a.get("timeout_s").and_then(Value::as_u64).unwrap_or(WAIT_DEFAULT_S).clamp(1, WAIT_MAX_S);
    let lookback = a.get("lookback_s").and_then(Value::as_u64).unwrap_or(WAIT_LOOKBACK_DEFAULT_S).min(WAIT_LOOKBACK_MAX_S);
    let mut f = args::<Filter>(a)?;
    let s = scope(hub, f.project.take(), ctx).await?;
    if let Scope::Unknown(t) = s {
        return Ok(t);
    }
    f.project = s.project();
    let head = s.head();
    let after = f.after.clone().filter(|x| !x.is_empty());
    let q = f.query(1, 1);
    let bookkeeping = |e: &glint_protocol::Envelope| matches!(e.kind.as_str(), "core.update" | "ctl.resume");
    let mut rx = hub.subscribe(); // first, so nothing falls between the stored check and the stream
    let started = chrono::Utc::now();
    let window = match &after {
        Some(id) => format!("stored events after {id}"),
        None if lookback > 0 => format!("the {lookback} s before the call"),
        None => "only new events (lookback_s=0)".to_owned(),
    };
    if after.is_some() || lookback > 0 {
        let stored = Query { limit: Some(EVENTS_MAX), before: None, ..q.clone() };
        let cutoff = started - chrono::Duration::seconds(i64::try_from(lookback).unwrap_or(0));
        let got = hub.query(stored).await.map_err(store_err)?;
        if let Some(e) = got.iter().rev().find(|e| !bookkeeping(e) && (after.is_some() || e.ts >= cutoff)) {
            let ago = (started - e.ts).num_milliseconds().max(0) as f64 / 1000.0;
            let body = serde_json::to_string(&e.payload).unwrap_or_default();
            return Ok(format!(
                "{head}Found in {window} (it happened {ago:.1} s before the call; newest match):\n{}\npayload: {}",
                line(e),
                clip(&body, 2000)
            ));
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Err(_) => return Ok(format!("{head}No matching event: searched {window}, then waited {timeout} s.")),
            Ok(Err(RecvError::Closed)) => return Err("Glint is shutting down.".into()),
            Ok(Err(RecvError::Lagged(_))) => continue,
            Ok(Ok(e)) => {
                if bookkeeping(&e) || !q.matches(&e) {
                    continue;
                }
                let body = serde_json::to_string(&e.payload).unwrap_or_default();
                return Ok(format!("{head}Arrived after the call (searched {window} first):\n{}\npayload: {}", line(&e), clip(&body, 2000)));
            }
        }
    }
}

async fn expect(hub: &Hub, mut r: glint_core::expect::Request, ctx: &Ctx) -> Result<String, String> {
    let x = r.expectation()?;
    let s = scope(hub, r.scope.project.take(), ctx).await?;
    if let Scope::Unknown(t) = s {
        return Ok(t);
    }
    r.scope.project = s.project();
    r.scope.timeout_s = Some(r.scope.timeout_s.unwrap_or(30).clamp(1, WAIT_MAX_S));
    let v = glint_core::expect::run(hub, x, r.scope).await.map_err(store_err)?;
    Ok(format!("{}{}", s.head(), v.report()))
}

fn pauses(hub: &Hub) -> String {
    let p = hub.control().pending();
    if p.is_empty() {
        return "No program is paused.".into();
    }
    let mut out = String::from("pause id · since · reason · location · run\n");
    for x in p {
        out.push_str(&format!(
            "{} · {} · {} · {}{} · {}\n",
            x.id,
            x.since.format("%H:%M:%S"),
            x.reason.as_deref().unwrap_or("-"),
            x.file.as_deref().unwrap_or("?"),
            x.line.map(|l| format!(":{l}")).unwrap_or_default(),
            x.run
        ));
    }
    out.push_str("Continue it with glint_pauses id=<pause id> (optionally value=… or stop=true).\n");
    out
}

#[derive(Deserialize)]
struct ResumeArgs {
    id: String,
    value: Option<Value>,
    #[serde(default)]
    stop: bool,
}

async fn resume(hub: &Hub, a: ResumeArgs) -> Result<String, String> {
    let r = if a.stop { Resolution::Stop } else { Resolution::Continue { value: a.value } };
    let info = hub.resume(&a.id, r.clone(), "mcp").await.map_err(|e| e.to_string())?;
    Ok(match r {
        Resolution::Stop => format!("Asked {} to stop (run {}).", info.id, info.run),
        Resolution::Continue { value: None } => format!("Continued {} (run {}).", info.id, info.run),
        Resolution::Continue { value: Some(v) } => format!("Continued {} with value {} (run {}).", info.id, v, info.run),
    })
}

fn agent_event(kind: &str, payload: Value, meta: Meta, project: Option<String>) -> IncomingEnvelope {
    IncomingEnvelope {
        v: None,
        id: None,
        ts: None,
        run: Some("mcp".into()),
        parent: None,
        project,
        origin: Origin {
            lang: Some("agent".into()),
            sdk: Some(format!("glint-mcp/{}", env!("CARGO_PKG_VERSION"))),
            ..Origin::default()
        },
        kind: kind.into(),
        payload,
        meta,
    }
}

async fn emit(hub: &Hub, e: IncomingEnvelope) -> Result<String, String> {
    let events = hub.normalise(vec![e]);
    let id = events[0].id.clone();
    hub.submit(events).await.map_err(|e| e.to_string())?;
    Ok(id)
}

#[derive(Deserialize)]
struct AnnotateArgs {
    id: String,
    note: String,
    color: Option<String>,
}

async fn annotate(hub: &Hub, a: AnnotateArgs) -> Result<String, String> {
    let target = hub.get(a.id.clone()).await.map_err(store_err)?.ok_or(format!("No event with id {}", a.id))?;
    let mut meta = json!({ "note": clip(&a.note, 2000) });
    if let Some(c) = a.color {
        meta["color"] = json!(c);
    }
    let update = agent_event("core.update", json!({ "target": a.id, "meta": meta }), Meta::default(), Some(target.project));
    emit(hub, update).await?;
    Ok(format!("Note attached to {}.", a.id))
}

#[derive(Deserialize)]
struct ShowArgs {
    format: String,
    content: String,
    label: Option<String>,
    project: Option<String>,
}

async fn show(hub: &Hub, a: ShowArgs, ctx: &Ctx) -> Result<String, String> {
    let (kind, payload) = match a.format.as_str() {
        "markdown" | "mermaid" | "text" => (format!("core.{}", a.format), json!({ "content": a.content })),
        "json" => {
            let v: Value = serde_json::from_str(&a.content).map_err(|e| format!("content is not JSON: {e}"))?;
            ("core.json".to_owned(), json!({ "content": v }))
        }
        other => return Err(format!("unsupported format `{other}`")),
    };
    debug_assert!(is_valid_kind(&kind));
    let meta = Meta { label: a.label.or(Some("agent".into())), color: Some("purple".into()), ..Meta::default() };
    let project = a.project.filter(|p| !p.is_empty()).or_else(|| ctx.project.clone());
    let id = emit(hub, agent_event(&kind, payload, meta, project.clone())).await?;
    Ok(match project {
        Some(p) => format!("Shown as {id} in project {p}."),
        None => format!("Shown as {id}."),
    })
}

#[derive(Deserialize)]
struct ClearArgs {
    project: Option<String>,
}

async fn clear(hub: &Hub, a: ClearArgs, ctx: &Ctx) -> Result<String, String> {
    let project = a.project.filter(|p| !p.is_empty()).or_else(|| ctx.project.clone());
    let id = emit(hub, agent_event("core.clear", json!({}), Meta::default(), project)).await?;
    Ok(format!("View cleared. Pass after={id} to glint_events to see only what happens from now on."))
}

#[derive(Deserialize)]
struct LlmArgs {
    project: Option<String>,
    model: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
}

async fn llm_calls(hub: &Hub, a: LlmArgs, ctx: &Ctx) -> Result<String, String> {
    let s = scope(hub, a.project, ctx).await?;
    if let Scope::Unknown(t) = s {
        return Ok(t);
    }
    let head = s.head();
    let limit = a.limit.unwrap_or(20).clamp(1, 100);
    let q = Query {
        project: s.project(),
        kind: Some("llm.call".into()),
        q: a.q.filter(|s| !s.is_empty()),
        // Over-fetch so a model filter still fills the page.
        limit: Some(if a.model.is_some() { limit * 5 } else { limit }),
        ..Query::default()
    };
    let mut calls = hub.query(q).await.map_err(store_err)?;
    if let Some(m) = a.model.as_deref().filter(|m| !m.is_empty()) {
        calls.retain(|e| e.payload.get("model").and_then(Value::as_str).is_some_and(|x| x.contains(m)));
    }
    let skip = calls.len().saturating_sub(limit);
    let calls = &calls[skip..];
    if calls.is_empty() {
        return Ok(format!("{head}No LLM calls recorded. Send OpenTelemetry GenAI spans to http://127.0.0.1:4318 or use an SDK."));
    }
    let (mut tin, mut tout, mut cost, mut lat, mut errors) = (0.0, 0.0, 0.0, 0.0, 0);
    let mut out = head;
    for e in calls {
        let p = &e.payload;
        let num = |v: Option<&Value>| v.and_then(Value::as_f64).unwrap_or(0.0);
        tin += num(p.pointer("/usage/input"));
        tout += num(p.pointer("/usage/output"));
        cost += num(p.get("cost_usd"));
        lat += num(p.get("latency_ms"));
        if p.get("error").is_some() {
            errors += 1;
        }
        out.push_str(&line(e));
        out.push('\n');
    }
    let n = calls.len() as f64;
    out.push_str(&format!(
        "Totals over {} calls: {tin:.0} input + {tout:.0} output tokens, avg latency {:.0} ms, {errors} errors{}\n",
        calls.len(),
        lat / n,
        if cost > 0.0 { format!(", cost ${cost:.4}") } else { String::new() }
    ));
    Ok(out)
}

// ---- eval datasets (glint_core::evals)

/// How many recent llm.call and core.update events candidates look through.
const EVAL_SCAN: usize = 1000;

#[derive(Deserialize)]
struct EvalCandidatesArgs {
    project: Option<String>,
    limit: Option<usize>,
}

async fn eval_candidates(hub: &Hub, a: EvalCandidatesArgs, ctx: &Ctx) -> Result<String, String> {
    let s = scope(hub, a.project, ctx).await?;
    if let Scope::Unknown(t) = s {
        return Ok(t);
    }
    let mut out = s.head();
    let limit = a.limit.unwrap_or(20).clamp(1, 100);
    let q = |kind: &str| Query { project: s.project(), kind: Some(kind.into()), limit: Some(EVAL_SCAN), ..Query::default() };
    let calls = hub.query(q("llm.call")).await.map_err(store_err)?;
    if calls.is_empty() {
        out.push_str("No LLM calls recorded. Send OpenTelemetry GenAI spans to http://127.0.0.1:4318 or use an SDK.");
        return Ok(out);
    }
    // Notes from glint_show id= note= (or the UI) on llm.call events.
    let updates = hub.query(q("core.update")).await.map_err(store_err)?;
    let notes: std::collections::HashMap<&str, &str> = updates
        .iter()
        .filter_map(|u| Some((u.payload.get("target")?.as_str()?, u.payload.pointer("/meta/note")?.as_str()?)))
        .collect();
    let mut ids = Vec::new();
    for e in calls.iter().rev() {
        let reason = glint_core::evals::failure_reason(e).or_else(|| notes.get(e.id.as_str()).map(|n| format!("note: {}", clip(n, 120))));
        if let Some(r) = reason {
            out.push_str(&format!("{} — {r}\n", line(e)));
            ids.push(e.id.as_str());
            if ids.len() >= limit {
                break;
            }
        }
    }
    if ids.is_empty() {
        out.push_str(&format!(
            "None of the last {} LLM calls failed, was cut off or has a note. Annotate a bad answer with glint_show id=<id> note=…, or save any call with glint_llm action=add.",
            calls.len()
        ));
    } else {
        out.push_str(&format!(
            "{} candidates, newest first. Save with glint_llm {{\"action\": \"add\", \"ids\": {}, \"dataset\": \"<name>\", \"label\": \"fail\"}}.",
            ids.len(),
            json!(ids)
        ));
    }
    Ok(out)
}

#[derive(Deserialize)]
struct EvalAddArgs {
    ids: Vec<String>,
    dataset: String,
    label: Option<String>,
    note: Option<String>,
}

async fn eval_add(hub: &Hub, a: EvalAddArgs) -> Result<String, String> {
    if a.ids.is_empty() {
        return Err("ids is empty: pass llm.call event ids (from glint_llm action=candidates or action=calls)".into());
    }
    let label = match a.label.as_deref() {
        None => glint_core::evals::Label::Unlabeled,
        Some(l) => glint_core::evals::Label::parse(l).ok_or(format!("label must be fail, pass or unlabeled, not `{l}`"))?,
    };
    let dataset = a.dataset.trim().to_owned();
    let (added, skipped) = hub.eval_add(dataset.clone(), a.ids, label, a.note.map(|n| clip(&n, 2000))).await.map_err(store_err)?;
    let mut out = format!("Saved {added} case(s) to {dataset}.");
    if added > 0 {
        let total = hub.eval_list(dataset.clone(), None).await.map_err(store_err)?.len();
        out.push_str(&format!(" It has {total} now. Export: `glint eval export {dataset}`; replay: `glint eval replay {dataset} --model <model>`."));
    }
    for s in skipped {
        out.push_str(&format!("\nSkipped: {s}"));
    }
    Ok(out)
}

#[derive(Deserialize)]
struct EvalListArgs {
    dataset: Option<String>,
    project: Option<String>,
}

async fn eval_list(hub: &Hub, a: EvalListArgs) -> Result<String, String> {
    let project = a.project.filter(|p| !p.is_empty() && p != "*");
    let Some(dataset) = a.dataset.filter(|d| !d.is_empty()) else {
        let ds = hub.eval_datasets(project).await.map_err(store_err)?;
        if ds.is_empty() {
            return Ok("No eval datasets yet. Find candidates with glint_llm action=candidates, save them with action=add.".into());
        }
        let mut out = String::from("Datasets (cases · fail · pass · last added):\n");
        for d in ds {
            out.push_str(&format!("- {} · {} · {} · {} · {}\n", d.dataset, d.cases, d.fail, d.pass, d.last.get(..19).unwrap_or(&d.last)));
        }
        return Ok(out);
    };
    let cases = hub.eval_list(dataset.clone(), project).await.map_err(store_err)?;
    if cases.is_empty() {
        return Ok(format!("Dataset {dataset} has no cases."));
    }
    let mut out = format!("Dataset {dataset}: {} cases\n", cases.len());
    for c in &cases {
        let model = c.input.get("model").and_then(Value::as_str).unwrap_or("?");
        let user = c
            .input
            .get("messages")
            .and_then(Value::as_array)
            .and_then(|m| m.iter().rev().find(|x| x.get("role").and_then(Value::as_str) == Some("user")))
            .map(crate::project::message_text)
            .unwrap_or_default();
        let answer = c.reference.as_ref().map_or_else(String::new, |r| match r.get("error").and_then(Value::as_str) {
            Some(e) => format!("ERROR {e}"),
            None => r.get("output").and_then(Value::as_array).and_then(|m| m.first()).map(crate::project::message_text).unwrap_or_default(),
        });
        out.push_str(&format!("{} [{}] {model} — {} ⇒ {}", c.id, c.label.as_str(), clip(&user, 100), clip(&answer, 80)));
        if let Some(n) = &c.note {
            out.push_str(&format!(" (note: {})", clip(n, 100)));
        }
        out.push('\n');
    }
    Ok(out)
}

#[derive(Deserialize)]
struct EvalExportArgs {
    dataset: String,
    max_chars: Option<usize>,
}

async fn eval_export(hub: &Hub, a: EvalExportArgs) -> Result<String, String> {
    let max = a.max_chars.unwrap_or(20_000).clamp(500, 100_000);
    let cases = hub.eval_list(a.dataset.clone(), None).await.map_err(store_err)?;
    if cases.is_empty() {
        return Ok(format!("Dataset {} has no cases.", a.dataset));
    }
    let mut out = String::new();
    for (i, c) in cases.iter().enumerate() {
        let l = c.export_line().to_string();
        if out.len() + l.len() + 1 > max {
            out.push_str(&format!(
                "… {} of {} cases shown; `glint eval export {} -o {}.jsonl` writes them all.",
                i,
                cases.len(),
                a.dataset,
                a.dataset
            ));
            return Ok(out);
        }
        out.push_str(&l);
        out.push('\n');
    }
    Ok(out)
}

#[derive(Deserialize)]
struct FragileArgs {
    project: Option<String>,
    path: Option<String>,
    limit: Option<usize>,
}

async fn fragile(hub: &Hub, a: FragileArgs, ctx: &Ctx) -> Result<String, String> {
    let s = scope(hub, a.project.clone(), ctx).await?;
    let project = match s {
        Scope::Unknown(t) => return Ok(t),
        Scope::All { .. } => return Ok("The fragile map is per project: call again with project=<name>.".into()),
        Scope::One { ref project, .. } => project.clone(),
    };
    // the agent's own folder only for its own project
    let root = if a.project.as_deref().is_none_or(|p| Some(p) == ctx.project.as_deref()) { ctx.root.clone() } else { None };
    let path = a.path.filter(|p| !p.trim().is_empty());
    let req = glint_index::Request { project, root, path: path.clone(), limit: Some(a.limit.unwrap_or(10).clamp(1, 50)), cached: false };
    let r = glint_index::report(hub, &req).await?;
    Ok(format!("{}{}", s.head(), glint_index::text::render(&r, path.as_deref())))
}

async fn code_map(hub: &Hub, a: FragileArgs, ctx: &Ctx) -> Result<String, String> {
    let s = scope(hub, a.project.clone(), ctx).await?;
    let project = match s {
        Scope::Unknown(t) => return Ok(t),
        Scope::All { .. } => return Ok("The code map is per project: call again with project=<name>.".into()),
        Scope::One { ref project, .. } => project.clone(),
    };
    let root = if a.project.as_deref().is_none_or(|p| Some(p) == ctx.project.as_deref()) { ctx.root.clone() } else { None };
    let path = a.path.filter(|p| !p.trim().is_empty());
    let req = glint_index::Request { project, root, path: path.clone(), limit: None, cached: false };
    let m = glint_index::map::code_map(hub, &req).await?;
    Ok(format!("{}{}", s.head(), glint_index::map::render(&m, path.as_deref())))
}

#[derive(Deserialize)]
struct CallersArgs {
    project: Option<String>,
    symbol: Option<String>,
    file: Option<String>,
    depth: Option<usize>,
}

async fn callers(hub: &Hub, a: CallersArgs, ctx: &Ctx) -> Result<String, String> {
    let s = scope(hub, a.project.clone(), ctx).await?;
    let project = match s {
        Scope::Unknown(t) => return Ok(t),
        Scope::All { .. } => return Ok("The call graph is per project: call again with project=<name>.".into()),
        Scope::One { ref project, .. } => project.clone(),
    };
    if a.symbol.as_deref().is_none_or(|x| x.trim().is_empty()) && a.file.as_deref().is_none_or(|x| x.trim().is_empty()) {
        return Ok(format!("{}Give symbol=<function or class> or file=<path>.", s.head()));
    }
    let root = if a.project.as_deref().is_none_or(|p| Some(p) == ctx.project.as_deref()) { ctx.root.clone() } else { None };
    let req = glint_index::nav::GraphRequest { project, root, file: a.file, symbol: a.symbol, depth: a.depth };
    let g = glint_index::nav::graph(hub, &req).await?;
    Ok(format!("{}{}", s.head(), glint_index::nav::render(&g)))
}

/// A failing test (`payload.test`): "test tests/test_cart.py::test_total failed at
/// tests/test_cart.py:9, expected 42, got 40".
pub(crate) fn test_line(p: &Value) -> Option<String> {
    let t = p.get("test")?;
    let name = t.get("name").and_then(Value::as_str)?;
    let short = |v: &Value| {
        let s = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
        s.chars().take(200).collect::<String>()
    };
    let mut out = format!("test {name} failed");
    if let Some(f) = t.get("file").and_then(Value::as_str) {
        out.push_str(&format!(" at {f}{}", t.get("line").and_then(Value::as_u64).map(|l| format!(":{l}")).unwrap_or_default()));
    }
    if t.get("expected").is_some() || t.get("actual").is_some() {
        out.push_str(&format!(", expected {}, got {}", short(t.get("expected").unwrap_or(&Value::Null)), short(t.get("actual").unwrap_or(&Value::Null))));
    }
    Some(out)
}

#[cfg(test)]
mod test_line_tests {
    #[test]
    fn a_failing_test_reads_as_one_line() {
        let p = serde_json::json!({"class": "AssertionError", "test": {"name": "cart › adds up", "file": "/app/cart.test.js", "line": 5, "expected": 42, "actual": 40}});
        assert_eq!(super::test_line(&p).unwrap(), "test cart › adds up failed at /app/cart.test.js:5, expected 42, got 40");
        assert!(super::test_line(&serde_json::json!({"class": "E"})).is_none());
    }
}
