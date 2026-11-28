//! The fragile code map: which files of a project are most likely to break next, and why.
//!
//! Runtime evidence Glint already stores (failures and their stacks, slow queries) is combined
//! with a light static map of the project's git checkout (definitions, references, tests) and git
//! churn. Design and formula: `docs/design/fragile-map.md`; why glintd reads checkouts at all:
//! ADR 0006. Language knowledge lives here, never in `glint-core`.

pub mod at;
pub mod git;
pub mod graph;
pub mod index;
pub mod map;
pub mod nav;
pub mod parse;
pub mod runtime;
pub mod scan;
pub mod text;

use std::collections::HashMap;
use std::path::PathBuf;

use chrono::{DateTime, SecondsFormat, Utc};
use glint_core::{Hub, Query};
use glint_protocol::Level;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use index::{Cached, Index, checkout_of, index_for, refresh_now, resolve_file, set_cache_dir};
use runtime::FileRuntime;

/// How many failures and queries a report reads, newest first.
const EVENTS_READ: usize = 2000;
/// Spots below this score are not listed unless something failed there.
const MIN_SCORE: f64 = 1.0;
const FNS_LISTED: usize = 6;
const FNS_DETAIL: usize = 40;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Request {
    pub project: String,
    /// A folder in the project's checkout, from a caller that knows it (CLI cwd, MCP root).
    pub root: Option<String>,
    /// One file (relative path) for its detail, or a folder prefix to narrow the list.
    pub path: Option<String>,
    pub limit: Option<usize>,
    /// Answer only from the cache; never wait for an index (the hook).
    #[serde(default, deserialize_with = "flag")]
    pub cached: bool,
}

/// `cached=1`, `cached=true` or a JSON bool.
fn flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Bool(b) => b,
        Value::String(s) => matches!(s.as_str(), "1" | "true" | "yes"),
        Value::Number(n) => n.as_u64().is_some_and(|n| n > 0),
        _ => false,
    })
}

/// One function of a spot: it failed, or no test mentions it.
#[derive(Debug, Clone, Serialize)]
pub struct FnSpot {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    pub failures: u32,
    /// Some test mentions it; `null` when the name is too common to tell.
    pub tested: Option<bool>,
}

/// One file in the ranking.
#[derive(Debug, Clone, Serialize)]
pub struct Spot {
    pub path: String,
    pub score: f64,
    pub failures: u32,
    pub broke_here: u32,
    pub slow_queries: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_failure: Option<String>,
    /// The newest failure's event id, and the index of the frame naming this file in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_event: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_frame: Option<usize>,
    /// The line in this file where the newest failure passed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_what: Option<String>,
    pub events: Vec<String>,
    pub commits: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_change: Option<String>,
    pub fan_in: u32,
    pub tested: Option<bool>,
    pub lines: u32,
    /// The score's parts, so the UI and agents can say why: runtime, churn, fan_in, untested.
    pub parts: Parts,
    /// The reasons in plain words, strongest first.
    pub reasons: Vec<String>,
    pub functions: Vec<FnSpot>,
    /// The file is in the indexed checkout (it can be opened by `project` + `file`).
    pub indexed: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Parts {
    pub runtime: f64,
    pub churn: f64,
    pub fan_in: f64,
    pub untested: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub project: String,
    /// The checkout indexed, and how it was found.
    pub root: Option<String>,
    pub root_from: String,
    /// Files indexed (0 without a checkout), whether churn could be read, whether files were left out.
    pub files: usize,
    pub git: bool,
    pub truncated: bool,
    /// The index is still being built (`cached=1`, first request): runtime-only for now.
    pub pending: bool,
    /// The last saved index, not yet checked against the files (glintd just started); a refresh
    /// runs in the background.
    pub stale: bool,
    pub indexed_at: Option<String>,
    /// Program failures of the project in the window.
    pub failures: u32,
    pub window_days: i64,
    pub spots: Vec<Spot>,
    /// Spots above the limit, left out.
    pub more: usize,
    /// One sentence that answers first.
    pub headline: String,
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() > n { format!("{}…", s.chars().take(n - 1).collect::<String>()) } else { s.to_owned() }
}

/// `just now`, `12 min ago`, `3 h ago`, `5 d ago`.
pub fn ago(t: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let s = (now - t).num_seconds().max(0);
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..172_800 => format!("{} h ago", s / 3600),
        _ => format!("{} d ago", s / 86_400),
    }
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Ranks the files of one checkout (or, with none, the paths failures named).
pub fn rank(ix: Option<&Index>, rt: &HashMap<String, FileRuntime>, now: DateTime<Utc>) -> Vec<Spot> {
    let empty = FileRuntime::default();
    let mut keys: Vec<&str> = rt.keys().map(String::as_str).collect();
    if let Some(ix) = ix {
        keys.extend(ix.files.iter().filter(|f| !f.is_test).map(|f| f.path.as_str()));
    }
    keys.sort_unstable();
    keys.dedup();
    let mut out: Vec<Spot> = Vec::new();
    for k in keys {
        let r = rt.get(k).unwrap_or(&empty);
        let file = ix.and_then(|ix| ix.get(k));
        let churn = ix.and_then(|ix| ix.churn.get(k));
        let tested = file.and_then(|f| f.tested);
        let fan_in = file.map_or(0, |f| f.fan_in);
        let parts = Parts {
            runtime: 4.0 * r.weight.ln_1p(),
            churn: 1.5 * churn.map_or(0.0, |c| c.weight).ln_1p(),
            fan_in: 0.75 * f64::from(fan_in).ln_1p(),
            untested: if tested == Some(false) { 1.0 } else { 0.0 },
        };
        let score = parts.runtime + parts.churn + parts.fan_in + parts.untested;
        if score < MIN_SCORE && r.failures == 0 {
            continue;
        }
        let mut reasons = Vec::new();
        if r.failures > 0 {
            let how = if r.broke_here == r.failures { "failed" } else if r.broke_here == 0 { "on the stack of" } else { "failed or on the stack of" };
            let times = if r.failures == 1 { "1 failure".to_owned() } else { format!("{} failures", r.failures) };
            let last = r.last.map(|t| format!(", last {}", ago(t, now))).unwrap_or_default();
            let what = r.last_what.as_deref().map(|w| format!(": {}", clip(w, 60))).unwrap_or_default();
            reasons.push(if how == "failed" { format!("{times}{last}{what}") } else { format!("{how} {times}{last}{what}") });
        }
        if r.slow_queries > 0 {
            reasons.push(format!("{} slow {} (≥ {} ms)", r.slow_queries, if r.slow_queries == 1 { "query" } else { "queries" }, runtime::SLOW_MS));
        }
        if let Some(c) = churn.filter(|c| c.commits > 0) {
            let last = c.last.map(|t| format!(", last {}", ago(t, now))).unwrap_or_default();
            reasons.push(format!("changed in {} {} in {} d{last}", c.commits, if c.commits == 1 { "commit" } else { "commits" }, git::CHURN_DAYS));
        }
        if fan_in >= 2 {
            reasons.push(format!("used by {fan_in} files"));
        }
        if tested == Some(false) {
            reasons.push("no test mentions it".into());
        }
        let functions = file.map(|f| functions(f, r)).unwrap_or_else(|| {
            r.functions.iter().map(|(n, c)| FnSpot { name: n.clone(), line: None, failures: *c, tested: None }).collect()
        });
        out.push(Spot {
            path: k.to_owned(),
            score: round1(score),
            failures: r.failures,
            broke_here: r.broke_here,
            slow_queries: r.slow_queries,
            last_failure: r.last.map(|t| t.to_rfc3339_opts(SecondsFormat::Secs, true)),
            last_event: r.last_event.clone(),
            last_frame: r.last_frame,
            last_line: r.last_line,
            last_what: r.last_what.clone(),
            events: r.events.clone(),
            commits: churn.map_or(0, |c| c.commits),
            last_change: churn.and_then(|c| c.last).map(|t| t.to_rfc3339_opts(SecondsFormat::Secs, true)),
            fan_in,
            tested,
            lines: file.map_or(0, |f| f.lines),
            parts: Parts { runtime: round1(parts.runtime), churn: round1(parts.churn), fan_in: round1(parts.fan_in), untested: parts.untested },
            reasons,
            functions,
            indexed: file.is_some(),
        });
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.failures.cmp(&a.failures)).then(a.path.cmp(&b.path)));
    out
}

/// A file's functions worth naming: failed ones first, then those no test mentions.
fn functions(f: &scan::FileInfo, r: &FileRuntime) -> Vec<FnSpot> {
    let mut out: Vec<FnSpot> = f
        .functions()
        .map(|(i, d)| FnSpot { name: d.name.clone(), line: Some(d.line), failures: r.functions.get(&d.name).copied().unwrap_or(0), tested: f.def_tested.get(i).copied().flatten() })
        .filter(|x| x.failures > 0 || x.tested == Some(false))
        .collect();
    // failing functions the scan did not see (closures, generated names)
    for (n, c) in &r.functions {
        if !out.iter().any(|x| &x.name == n) {
            out.push(FnSpot { name: n.clone(), line: None, failures: *c, tested: None });
        }
    }
    out.sort_by(|a, b| b.failures.cmp(&a.failures).then((a.tested == Some(false)).cmp(&(b.tested == Some(false))).reverse()).then(a.line.cmp(&b.line)));
    out
}

/// The checkout of `project`: the caller's folder when it belongs to the project, else the newest
/// event's file or working directory that lies in a checkout of it on this machine.
pub async fn find_root(hub: &Hub, project: &str, hint: Option<&str>) -> (Option<PathBuf>, String) {
    let of_project = |dir: &std::path::Path| {
        let d = dir.to_string_lossy();
        glint_core::project::resolve(&d).map(|r| r.project).or_else(|| glint_core::project::folder_name(&d)).as_deref() == Some(project)
    };
    if let Some(h) = hint.map(str::trim).filter(|h| !h.is_empty()) {
        let dir = std::path::Path::new(h);
        if let Some(root) = checkout_of(h).or_else(|| git::toplevel(dir)).filter(|r| of_project(r)) {
            return (Some(root), "the caller's folder".into());
        }
    }
    let q = Query { project: Some(project.to_owned()), limit: Some(300), ..Query::default() };
    let Ok(events) = hub.query(q).await else { return (None, "the store could not be read".into()) };
    for e in events.iter().rev() {
        let mut paths: Vec<&str> = e.origin.file.iter().chain(e.origin.cwd.iter()).map(String::as_str).collect();
        if let Some(frames) = e.payload.get("frames").and_then(Value::as_array) {
            paths.extend(frames.iter().filter_map(|f| f.get("file").and_then(Value::as_str)));
        }
        for p in paths {
            if let Some(root) = checkout_of(p).filter(|r| of_project(r)) {
                return (Some(root), format!("event {}", e.id));
            }
        }
    }
    (None, "no event of this project names a folder on this machine".into())
}

/// What both views stand on: the checkout's index (when there is one) and the runtime evidence.
pub(crate) struct Evidence {
    pub now: DateTime<Utc>,
    pub root: Option<PathBuf>,
    pub root_from: String,
    pub ix: Option<std::sync::Arc<Index>>,
    pub pending: bool,
    pub stale: bool,
    pub rt: HashMap<String, FileRuntime>,
    pub in_window: usize,
}

pub(crate) async fn evidence(hub: &Hub, project: &str, req: &Request) -> Result<Evidence, String> {
    let now = Utc::now();
    let (root, root_from) = find_root(hub, project, req.root.as_deref()).await;
    let (ix, pending, stale) = match &root {
        Some(r) => match index_for(r.clone(), project.to_owned(), !req.cached).await {
            Cached::Ready { index, stale } => (Some(index), false, stale),
            Cached::Building => (None, true, false),
        },
        None => (None, false, false),
    };
    let failing = Query { project: Some(project.to_owned()), level: Some(Level::Error), limit: Some(EVENTS_READ), ..Query::default() };
    let failures = hub.query(failing).await.map_err(|e| e.to_string())?;
    let slow = Query { project: Some(project.to_owned()), kind: Some("sql.query".into()), limit: Some(EVENTS_READ), ..Query::default() };
    let queries = hub.query(slow).await.map_err(|e| e.to_string())?;
    let mut rt = runtime::collect(ix.as_deref(), &failures, &queries, now);
    // No index yet (a fresh checkout): name the files the failures point at relative to the
    // checkout, as the index would, and leave out the ones outside it (the runtime, installed code).
    if ix.is_none()
        && let Some(r) = &root
    {
        rt = rt
            .into_iter()
            .filter_map(|(k, v)| std::path::Path::new(&k).strip_prefix(r).ok().map(|p| (p.to_string_lossy().replace('\\', "/"), v)))
            .collect();
    }
    let in_window = failures.iter().filter(|e| runtime::is_failure(e) && (now - e.ts).num_days() < runtime::WINDOW_DAYS).count();
    Ok(Evidence { now, root, root_from, ix, pending, stale, rt, in_window })
}

/// The fragile map of `req.project`.
pub async fn report(hub: &Hub, req: &Request) -> Result<Report, String> {
    let project = req.project.trim();
    if project.is_empty() || project == "*" {
        return Err("the fragile map is per project: name one".into());
    }
    let Evidence { now, root, root_from, ix, pending, stale, rt, in_window } = evidence(hub, project, req).await?;
    let mut spots = rank(ix.as_deref(), &rt, now);

    if let Some(p) = req.path.as_deref().map(|p| p.trim().trim_start_matches("./")).filter(|p| !p.is_empty()) {
        let exact = spots.iter().any(|s| s.path == p) || ix.as_ref().is_some_and(|ix| ix.get(p).is_some());
        if exact {
            spots.retain(|s| s.path == p);
            if spots.is_empty()
                && let Some(ix) = &ix
                && let Some(f) = ix.get(p)
            {
                // below the bar, but asked for: show it anyway with its zero score
                let mut one = rank(Some(&Index::from_files(&ix.root, &ix.project, vec![f.clone()], HashMap::new())), &HashMap::new(), now);
                one.retain(|s| s.path == p);
                spots = one;
            }
        } else {
            let prefix = p.trim_end_matches('/');
            spots.retain(|s| s.path.starts_with(prefix) && s.path[prefix.len()..].starts_with('/'));
        }
        if exact {
            for s in &mut spots {
                s.functions.truncate(FNS_DETAIL);
            }
        }
    }
    let limit = req.limit.unwrap_or(20).clamp(1, 200);
    let more = spots.len().saturating_sub(limit);
    spots.truncate(limit);
    if req.path.is_none() {
        for s in &mut spots {
            s.functions.truncate(FNS_LISTED);
        }
    }
    let headline = headline(&spots, in_window, ix.is_some(), pending, root.is_some(), now);
    Ok(Report {
        project: project.to_owned(),
        root: root.as_ref().map(|r| r.display().to_string()),
        root_from,
        files: ix.as_ref().map_or(0, |ix| ix.files.len()),
        git: ix.as_ref().is_some_and(|ix| ix.git),
        truncated: ix.as_ref().is_some_and(|ix| ix.truncated),
        pending,
        stale,
        indexed_at: ix.as_ref().map(|ix| ix.built.to_rfc3339_opts(SecondsFormat::Secs, true)),
        failures: u32::try_from(in_window).unwrap_or(u32::MAX),
        window_days: runtime::WINDOW_DAYS,
        spots,
        more,
        headline,
    })
}

pub(crate) fn headline(spots: &[Spot], failures: usize, indexed: bool, pending: bool, have_root: bool, now: DateTime<Utc>) -> String {
    let failing: Vec<&Spot> = spots.iter().filter(|s| s.broke_here > 0).collect();
    if let Some(top) = failing.iter().max_by(|a, b| a.broke_here.cmp(&b.broke_here).then(a.score.total_cmp(&b.score))) {
        let last = top.last_failure.as_deref().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| format!(", last {}", ago(t.with_timezone(&Utc), now))).unwrap_or_default();
        let times = if top.broke_here == 1 { "once".to_owned() } else { format!("{}×", top.broke_here) };
        return match failing.len() {
            1 => format!("{} failed {times} in {} days{last}.", top.path, runtime::WINDOW_DAYS),
            n => format!("{n} files failed in {} days; {} most, {times}{last}.", runtime::WINDOW_DAYS, top.path),
        };
    }
    let base = if failures > 0 {
        format!("{failures} failures in {} days, none in this project's files", runtime::WINDOW_DAYS)
    } else {
        format!("Nothing failed here in {} days", runtime::WINDOW_DAYS)
    };
    if pending {
        format!("{base}. Indexing the checkout; churn and tests follow in a moment.")
    } else if indexed {
        format!("{base}. Ranked by churn, use and tests.")
    } else if have_root {
        format!("{base}.")
    } else {
        format!("{base}. No checkout of it on this machine, so no churn or tests.")
    }
}

#[cfg(test)]
mod tests;
