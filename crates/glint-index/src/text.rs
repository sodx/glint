//! The map as text for agents and terminals: one line per file, details for one file on request
//! (CLAUDE.md invariant 8).

use crate::{FnSpot, Report, Spot};

fn func(f: &FnSpot) -> String {
    let at = f.line.map(|l| format!(":{l}")).unwrap_or_default();
    let mut parts = Vec::new();
    if f.failures > 0 {
        parts.push(if f.failures == 1 { "failed once".to_owned() } else { format!("failed {}×", f.failures) });
    }
    if f.tested == Some(false) {
        parts.push("no test".into());
    }
    format!("{}{at} {}", f.name, parts.join(", "))
}

fn row(i: usize, s: &Spot) -> String {
    let mut t = format!("{}. {} {:.1} — {}", i + 1, s.path, s.score, s.reasons.join(" · "));
    let failing: Vec<String> = s.functions.iter().filter(|f| f.failures > 0).take(2).map(|f| format!("{} {}×", f.name, f.failures)).collect();
    if !failing.is_empty() {
        t.push_str(&format!(" · in {}", failing.join(", ")));
    }
    if let Some(id) = &s.last_event {
        t.push_str(&format!(" [{id}]"));
    }
    t
}

fn head(r: &Report) -> String {
    let mut t = match &r.root {
        Some(root) if r.pending => format!("Fragile spots in {root} (indexing; runtime evidence only for now)\n"),
        Some(root) => format!(
            "Fragile spots in {root} ({} files{}{}; score = runtime + churn + fan-in + untested)\n",
            r.files,
            if r.git { ", git churn 90 d" } else { ", no git" },
            if r.truncated { ", file cap reached" } else { "" }
        ),
        None => format!("Fragile spots in {} ({}; runtime only)\n", r.project, r.root_from),
    };
    t.push_str(&r.headline);
    t.push('\n');
    t
}

/// The ranking, one line per file.
pub fn compact(r: &Report) -> String {
    let mut t = head(r);
    if r.spots.is_empty() {
        t.push_str("No file stands out.\n");
        return t;
    }
    for (i, s) in r.spots.iter().enumerate() {
        t.push_str(&row(i, s));
        t.push('\n');
    }
    if r.more > 0 {
        t.push_str(&format!("({} more below; raise limit to see them)\n", r.more));
    }
    t.push_str("glint_fragile path=<file> lists that file's weak functions and failing events; glint_events id=<id> shows one.\n");
    t
}

/// One file: score parts, every reason, its weak functions and failing events.
pub fn detail(r: &Report, s: &Spot) -> String {
    let mut t = head(r);
    t.push_str(&format!(
        "{} score {:.1} (runtime {:.1} + churn {:.1} + fan-in {:.1} + untested {:.0}){}\n",
        s.path,
        s.score,
        s.parts.runtime,
        s.parts.churn,
        s.parts.fan_in,
        s.parts.untested,
        if s.lines > 0 { format!(", {} lines", s.lines) } else { String::new() }
    ));
    for reason in &s.reasons {
        t.push_str(&format!("- {reason}\n"));
    }
    if !s.functions.is_empty() {
        t.push_str("Functions:\n");
        for f in &s.functions {
            t.push_str(&format!("  {}\n", func(f)));
        }
    }
    if !s.events.is_empty() {
        t.push_str(&format!("Failing events, newest first: {}\n", s.events.join(" ")));
    }
    t
}

/// What an agent reads: the detail when `path` named one file, else the ranking.
pub fn render(r: &Report, path: Option<&str>) -> String {
    match (path, r.spots.as_slice()) {
        (Some(p), [one]) if one.path == p.trim().trim_start_matches("./") => detail(r, one),
        _ => compact(r),
    }
}
