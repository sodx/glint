//! The runtime half: what failed, where, how often and how lately, from the events Glint stored.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use glint_protocol::{Envelope, Level};
use serde_json::Value;

use crate::index::Index;

/// Failures older than this do not count.
pub const WINDOW_DAYS: i64 = 30;
/// Half-life of a failure's weight, in hours.
const HALF_LIFE_H: f64 = 72.0;
/// Weight of a file further down a failure's stack than where it broke.
const ON_STACK: f64 = 0.25;
/// A query this slow counts against its file.
pub const SLOW_MS: f64 = 500.0;
const SLOW_WEIGHT: f64 = 0.3;
const EVENTS_KEPT: usize = 5;

/// One file's runtime evidence.
#[derive(Clone, Debug, Default)]
pub struct FileRuntime {
    /// Failures that broke in this file or passed through it.
    pub failures: u32,
    /// Of those, the ones that broke here.
    pub broke_here: u32,
    pub slow_queries: u32,
    /// Weighted sum (recency × position), slow queries included.
    pub weight: f64,
    pub last: Option<DateTime<Utc>>,
    /// The newest failure: its id, the frame index in it naming this file, and what it said.
    pub last_event: Option<String>,
    pub last_frame: Option<usize>,
    pub last_line: Option<u32>,
    pub last_what: Option<String>,
    /// Failures by function name (last segment: `Pricing.fee_for` → `fee_for`).
    pub functions: BTreeMap<String, u32>,
    /// Newest failing event ids, at most five.
    pub events: Vec<String>,
}

/// What a failure is about, in a few words: `KeyError: 'EU-SE'`.
pub fn what(e: &Envelope) -> String {
    let p = &e.payload;
    let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("");
    let t = match e.kind.as_str() {
        "core.exception" => format!("{}: {}", s("class"), s("message")),
        "core.log" => s("message").to_owned(),
        "sql.query" => format!("SQL error: {}", p.get("error").map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string())).unwrap_or_default()),
        "core.span" => format!("{} failed", s("name")),
        k => k.to_owned(),
    };
    let t = t.trim_matches([':', ' ']).replace('\n', " ");
    if t.chars().count() > 80 { format!("{}…", t.chars().take(79).collect::<String>()) } else { t }
}

/// A program failure, as the store counts them: error level or worse, not bookkeeping, not an
/// agent's own tool.
pub fn is_failure(e: &Envelope) -> bool {
    e.level() >= Level::Error && !matches!(e.kind.as_str(), "core.update" | "ctl.resume") && e.origin.lang.as_deref() != Some("agent")
}

fn short_fn(f: &str) -> String {
    let f = f.trim_end_matches("()");
    let cut = [".", "::", "\\", "->", "#"].iter().filter_map(|sep| f.rfind(sep).map(|i| i + sep.len())).max().unwrap_or(0);
    f[cut..].to_owned()
}

/// A file a failure touched.
struct Hit {
    file: String,
    frame: Option<usize>,
    line: Option<u32>,
    func: Option<String>,
    broke_here: bool,
}

/// Where a path lands: an indexed file, or (no checkout) the path itself.
fn key(ix: Option<&Index>, path: &str) -> Option<String> {
    match ix {
        Some(ix) => ix.lookup(path).map(|i| ix.files[i].path.clone()),
        None => Some(path.to_owned()),
    }
}

/// Runtime evidence per file from `failures` and `queries` (events in any order).
pub fn collect(ix: Option<&Index>, failures: &[Envelope], queries: &[Envelope], now: DateTime<Utc>) -> HashMap<String, FileRuntime> {
    let mut out: HashMap<String, FileRuntime> = HashMap::new();
    let recency = |ts: DateTime<Utc>| {
        let h = (now - ts).num_seconds().max(0) as f64 / 3600.0;
        0.5f64.powf(h / HALF_LIFE_H)
    };
    let mut sorted: Vec<&Envelope> = failures.iter().filter(|e| is_failure(e) && (now - e.ts).num_days() < WINDOW_DAYS).collect();
    sorted.sort_by_key(|e| std::cmp::Reverse(e.ts)); // newest first, so `last_*` is set once
    for e in sorted {
        let r = recency(e.ts);
        let mut hits: Vec<Hit> = Vec::new();
        if let Some(frames) = e.payload.get("frames").and_then(Value::as_array) {
            for (i, f) in frames.iter().enumerate() {
                if f.get("vendor") == Some(&Value::Bool(true)) {
                    continue;
                }
                let Some(file) = f.get("file").and_then(Value::as_str) else { continue };
                let Some(k) = key(ix, file) else { continue };
                if hits.iter().any(|h| h.file == k) {
                    continue;
                }
                let func = f.get("fn").or_else(|| f.get("function")).and_then(Value::as_str).map(short_fn);
                let first = hits.is_empty();
                let line = f.get("line").and_then(Value::as_u64).and_then(|l| u32::try_from(l).ok());
                hits.push(Hit { file: k, frame: Some(i), line, func, broke_here: first });
            }
        }
        if hits.is_empty()
            && let Some(k) = e.origin.file.as_deref().and_then(|f| key(ix, f))
        {
            hits.push(Hit { file: k, frame: None, line: e.origin.line, func: e.origin.function.as_deref().map(short_fn), broke_here: true });
        }
        for Hit { file: k, frame, line, func, broke_here: broke } in hits {
            let fr = out.entry(k).or_default();
            fr.failures += 1;
            fr.broke_here += u32::from(broke);
            fr.weight += r * if broke { 1.0 } else { ON_STACK };
            if fr.last.is_none() {
                fr.last = Some(e.ts);
                fr.last_event = Some(e.id.clone());
                fr.last_frame = frame;
                fr.last_line = line;
                fr.last_what = Some(what(e));
            }
            if let Some(f) = func.filter(|f| !f.is_empty() && f != "<module>" && f != "{closure}") {
                *fr.functions.entry(f).or_default() += 1;
            }
            if fr.events.len() < EVENTS_KEPT {
                fr.events.push(e.id.clone());
            }
        }
    }
    for q in queries {
        if q.kind != "sql.query" || (now - q.ts).num_days() >= WINDOW_DAYS {
            continue;
        }
        let slow = q.payload.get("duration_ms").and_then(Value::as_f64).is_some_and(|d| d >= SLOW_MS);
        if !slow {
            continue;
        }
        let Some(k) = q.origin.file.as_deref().and_then(|f| key(ix, f)) else { continue };
        let fr = out.entry(k).or_default();
        fr.slow_queries += 1;
        fr.weight += SLOW_WEIGHT * recency(q.ts);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_names_lose_their_owner() {
        assert_eq!(short_fn("Pricing.fee_for"), "fee_for");
        assert_eq!(short_fn("App\\Http\\OrderController::store"), "store");
        assert_eq!(short_fn("glint_core::hub::Hub::submit"), "submit");
        assert_eq!(short_fn("renderTotal"), "renderTotal");
    }
}
