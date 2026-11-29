//! A failed run against the last passing run of the same thing: what differs.
//!
//! "The same thing" ([`identity`]) depends on the run's kind:
//!
//! - a **request**: its method and route, with id-like path segments blanked
//!   (`GET /orders/771` and `GET /orders/9` are both `GET /orders/:id`), query string left out;
//! - a **test** run: its runner (`pytest`, `jest`…, the summary's first word), and among those
//!   the runs with the same number of tests come first, so a run of one file is not compared
//!   with the whole suite when a run of that file exists;
//! - a **job** or **script**: the calling file of its first event, plus its name (root measure or
//!   first label) with numbers and quoted values blanked;
//! - a **browser** page: its URL without query, id-like path segments blanked;
//! - an agent session: never compared.
//!
//! Always within one project (with the names folded into it). A passing run has no failures
//! (failures a passing test run expected do not count against it). The base is the newest
//! passing run that started before the failed one; when none did, the next passing run after it
//! (what the run looks like once fixed).
//!
//! What is compared, step by step in run order: values sent with `glint()` (by label and calling
//! line), SQL statements (by shape: literals and placeholders blanked) with their bindings, row
//! counts and errors, outgoing HTTP calls (method and URL shape) and their status, log lines
//! (by template) present in only one run, timings that changed a lot, and the values the
//! failing frame held. Steps the passing run took after the point where the failed run stopped
//! are counted, not listed: the failed run never got there.

use std::collections::HashMap;
use std::sync::LazyLock;

use glint_protocol::{Envelope, Level};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use crate::RunSummary;
use crate::grouping::{self, template};

/// Events read per run.
pub const EVENTS_PER_RUN: usize = 2000;
/// A duration "changed a lot": this many times longer or shorter, and by at least
/// [`TIMING_MIN_MS`].
pub const TIMING_RATIO: f64 = 3.0;
pub const TIMING_MIN_MS: f64 = 100.0;
/// Items kept in a diff; the rest are counted.
pub const MAX_ITEMS: usize = 40;

static METHOD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS) +(\S+)").expect("regex"));
static IDLIKE: LazyLock<Regex> = LazyLock::new(|| {
    // 771, 3f2a9c1e…, a uuid, o2, ord_99, u-123: what changes between two requests of one route.
    Regex::new(r"^(?:\d+|(?:0x)?[0-9a-fA-F]{8,}(?:-[0-9a-fA-F]{4,})*|[A-Za-z]{1,4}[-_]?\d+)$").expect("regex")
});
static TEST_COUNTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+) (failed|errors?|passed|skipped)").expect("regex"));
static SQL_QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"'(?:[^']|'')*'").expect("regex"));
static SQL_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d+(?:\.\d+)?\b").expect("regex"));
static SQL_PARAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\d+|:[A-Za-z_]\w*|@[A-Za-z_]\w*|\?\d*").expect("regex"));
static SQL_LIST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(\s*\?(?:\s*,\s*\?)+\s*\)").expect("regex"));
static SQL_VALUES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bVALUES\s*\(\?\)(?:\s*,\s*\(\?\))+").expect("regex"));
static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("regex"));

/// A path with id-like segments blanked: `/orders/771/items` is `/orders/:id/items`.
pub fn route(path: &str) -> String {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    // `v1`, `v2`: API versions, part of the route.
    let version = |s: &str| s.len() <= 3 && s.starts_with('v') && s[1..].bytes().all(|b| b.is_ascii_digit());
    path.split('/').map(|s| if IDLIKE.is_match(s) && !version(s) { ":id" } else { s }).collect::<Vec<_>>().join("/")
}

/// A URL with its query left out and id-like path segments blanked, scheme kept off:
/// `https://api.x.com/v1/charges/ch_42?expand=1` is `api.x.com/v1/charges/:id`.
pub fn url_shape(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    route(rest)
}

/// What one SQL statement is, whatever values it ran with: literals and placeholders become
/// `?`, lists of them one `(?)`, whitespace one space.
pub fn sql_shape(sql: &str) -> String {
    let s = SQL_QUOTED.replace_all(sql.trim(), "?");
    let s = SQL_PARAM.replace_all(&s, "?");
    let s = SQL_NUMBER.replace_all(&s, "?");
    let s = SPACE.replace_all(&s, " ");
    let s = SQL_LIST.replace_all(&s, "(?)");
    let s = SQL_VALUES.replace_all(&s, "VALUES (?)");
    s.trim_end_matches(';').trim().chars().take(400).collect()
}

/// A test run's runner and how many tests it counted, from its summary name
/// (`pytest: 2 failed, 41 passed in 3.2 s` is `("pytest", 43)`).
pub fn test_counts(name: &str) -> Option<(String, u64)> {
    let (runner, rest) = name.split_once(": ")?;
    let total = TEST_COUNTS.captures_iter(rest).filter_map(|c| c[1].parse::<u64>().ok()).sum();
    Some((runner.trim().to_owned(), total))
}

/// What makes two runs "the same thing" (see the module docs), or `None` for runs never compared.
pub fn identity(r: &RunSummary) -> Option<String> {
    let kind = if r.kind.is_empty() { grouping::run_kind(r) } else { r.kind.as_str() };
    match kind {
        "agent" => None,
        "request" => [r.name.as_deref(), r.head.as_deref()]
            .into_iter()
            .flatten()
            .find_map(|s| METHOD.captures(s))
            .map(|c| format!("request {} {}", &c[1], route(&c[2]))),
        "test" => r.name.as_deref().and_then(test_counts).map(|(runner, _)| format!("test {runner}")),
        "browser" => r.file.as_deref().map(|f| format!("browser {}", url_shape(f))),
        k => {
            let name = r.name.as_deref().map(template).filter(|n| !n.is_empty());
            if r.file.is_none() && name.is_none() {
                return None;
            }
            Some(format!("{k} {}{}", r.file.as_deref().unwrap_or("-"), name.map(|n| format!(" · {n}")).unwrap_or_default()))
        }
    }
}

/// A run with no failures of its own.
pub fn passed(r: &RunSummary) -> bool {
    r.errors == 0 && !r.agent
}

/// The run to compare `run` with: the newest passing run of the same thing that started
/// before it, else the oldest passing one after it. `runs` is any order; `None` when no run
/// matches. Test runs with the same number of tests are preferred.
pub fn find_base<'a>(run: &RunSummary, runs: &'a [RunSummary]) -> Option<&'a RunSummary> {
    let id = identity(run)?;
    let mut same: Vec<&RunSummary> = runs.iter().filter(|r| r.run != run.run && passed(r) && identity(r).as_deref() == Some(id.as_str())).collect();
    if let Some(total) = run.name.as_deref().and_then(test_counts).map(|(_, n)| n) {
        let exact: Vec<&RunSummary> = same.iter().copied().filter(|r| r.name.as_deref().and_then(test_counts).map(|(_, n)| n) == Some(total)).collect();
        if !exact.is_empty() {
            same = exact;
        }
    }
    let before = same.iter().copied().filter(|r| r.first < run.first).max_by(|a, b| a.first.cmp(&b.first));
    before.or_else(|| same.iter().copied().filter(|r| r.first >= run.first).min_by(|a, b| a.first.cmp(&b.first)))
}

/// One run, as a diff names it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunRef {
    pub run: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub first: String,
    pub last: String,
    pub events: u64,
    pub errors: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// How long it took: its root measure, else first to last event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<f64>,
}

impl RunRef {
    pub fn of(r: &RunSummary, events: &[Envelope]) -> Self {
        let branch = events.iter().find_map(|e| e.origin.extra.get("branch").and_then(Value::as_str)).map(str::to_owned);
        RunRef {
            run: r.run.clone(),
            kind: r.kind.clone(),
            name: r.name.clone().or_else(|| r.head.clone()),
            first: r.first.clone(),
            last: r.last.clone(),
            events: r.events,
            errors: r.errors,
            worktree: r.worktree.clone(),
            branch,
            duration_ms: duration(r, events),
        }
    }
}

/// How long a run took: its root measure, else the time from its first to its last event.
pub fn duration(r: &RunSummary, events: &[Envelope]) -> Option<f64> {
    events
        .iter()
        .rev()
        .find(|e| e.kind == "core.measure" && e.parent.is_none())
        .and_then(|e| e.payload.get("duration_ms").and_then(Value::as_f64))
        .or_else(|| {
            let a = chrono::DateTime::parse_from_rfc3339(&r.first).ok()?;
            let b = chrono::DateTime::parse_from_rfc3339(&r.last).ok()?;
            let ms = (b - a).num_milliseconds();
            (r.events > 1 && ms >= 0).then_some(ms as f64)
        })
}

/// One difference.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiffItem {
    /// `value`, `sql`, `http`, `log` or `timing`.
    pub area: &'static str,
    /// What it is about: `cart.total @ cart.py:41`, a SQL shape, `POST api.x.com/v1/charges`.
    pub what: String,
    /// In the failed run; `None`: not there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// In the passing run; `None`: not there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The event in the failed run, else in the passing one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// How telling it is, higher first.
    #[serde(skip)]
    pub score: u32,
}

impl DiffItem {
    /// One short line: `sql SELECT … FROM coupons WHERE code = ?: rows 0, was 1`.
    pub fn line(&self, width: usize) -> String {
        let what = clip(&self.what, width);
        match (&self.run, &self.base) {
            (Some(r), Some(b)) => format!("{} {what}: {}, was {}", self.area, clip(r, width), clip(b, width)),
            (Some(r), None) if r == LOGGED => format!("{} {what}: only in this run", self.area),
            (None, Some(b)) if b == LOGGED => format!("{} {what}: only in the passing run", self.area),
            (Some(r), None) => format!("{} {what}: only in this run ({})", self.area, clip(r, width)),
            (None, Some(b)) => format!("{} {what}: only in the passing run ({})", self.area, clip(b, width)),
            (None, None) => format!("{} {what}", self.area),
        }
    }
}

/// What a log line present in one run only shows as its value: the line is its `what`.
pub const LOGGED: &str = "logged";

/// What the failing frame held.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FailureAt {
    pub id: String,
    pub title: String,
    /// `cart.py:41`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// The values line (`glint_core::values`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<String>,
}

/// A failed run against its base.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunDiff {
    pub run: RunRef,
    /// The passing run compared with; `None`: no passing run of the same thing ([`RunDiff::why`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<RunRef>,
    /// What "the same thing" was (see [`identity`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same: Option<String>,
    /// `before` (the base started earlier), `after` (the next passing run) or `asked` (given).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_is: Option<&'static str>,
    /// Why there is no base.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Most telling first.
    pub items: Vec<DiffItem>,
    /// Items left out after [`MAX_ITEMS`].
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
    /// Steps the passing run took after the failed run stopped.
    #[serde(skip_serializing_if = "is_zero")]
    pub later: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<FailureAt>,
    /// The most telling difference, one line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headline: Option<String>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_owned()
    } else {
        format!("{}…", s.chars().take(n.saturating_sub(1)).collect::<String>())
    }
}

fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn compact(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// One step of a run, keyed so the same step of another run finds it.
struct Step<'a> {
    area: &'static str,
    key: String,
    what: String,
    e: &'a Envelope,
}

fn steps(events: &[Envelope]) -> Vec<Step<'_>> {
    let mut out = Vec::new();
    for e in events {
        let p = &e.payload;
        let step = match e.kind.as_str() {
            "core.value" => {
                let label = e.meta.label.clone().unwrap_or_default();
                let at = e.origin.file.as_deref().map(|f| format!("{}{}", base_name(f), e.origin.line.map(|l| format!(":{l}")).unwrap_or_default()));
                let what = match (label.is_empty(), &at) {
                    (false, Some(a)) => format!("{label} @ {a}"),
                    (false, None) => label.clone(),
                    (true, Some(a)) => a.clone(),
                    (true, None) => "glint()".to_owned(),
                };
                Some(("value", what.clone(), what))
            }
            "sql.query" => p.get("sql").and_then(Value::as_str).map(|s| {
                let shape = sql_shape(s);
                ("sql", shape.clone(), shape)
            }),
            "http.request" => {
                let m = p.get("method").and_then(Value::as_str).unwrap_or("GET").to_uppercase();
                p.get("url").and_then(Value::as_str).map(|u| {
                    let w = format!("{m} {}", url_shape(u));
                    ("http", w.clone(), w)
                })
            }
            "core.log" => p.get("message").and_then(Value::as_str).map(|m| {
                let t = template(m);
                ("log", t.clone(), m.lines().next().unwrap_or("").to_owned())
            }),
            "core.measure" if e.parent.is_some() => p.get("name").and_then(Value::as_str).map(|n| {
                let t = template(n);
                ("measure", t.clone(), t)
            }),
            _ => None,
        };
        if let Some((area, key, what)) = step {
            out.push(Step { area, key: format!("{area} {key}"), what, e });
        }
    }
    out
}

fn ms(e: &Envelope) -> Option<f64> {
    e.payload.get("duration_ms").and_then(Value::as_f64)
}

fn ordinal(i: usize) -> String {
    match i + 1 {
        1 => "1st".into(),
        2 => "2nd".into(),
        3 => "3rd".into(),
        n => format!("{n}th"),
    }
}

/// The failure in `events` to show values of: the first with frame values, else the first.
fn failure_at(events: &[Envelope]) -> Option<FailureAt> {
    let fails: Vec<&Envelope> = events.iter().filter(|e| grouping::is_failure(e) && e.meta.extra.get("expected").is_none()).collect();
    let e = fails.iter().find(|e| crate::values::line(e).is_some()).or(fails.first())?;
    let (file, line) = grouping::throw_site(e);
    Some(FailureAt {
        id: e.id.clone(),
        title: grouping::title(e),
        at: file.map(|f| format!("{}{}", base_name(&f), line.map(|l| format!(":{l}")).unwrap_or_default())),
        values: crate::values::line(e),
    })
}

/// A run with no base to compare with.
pub fn without_base(run: &RunSummary, events: &[Envelope], why: impl Into<String>) -> RunDiff {
    RunDiff {
        run: RunRef::of(run, events),
        base: None,
        same: identity(run),
        base_is: None,
        why: Some(why.into()),
        items: Vec::new(),
        more: 0,
        later: 0,
        failure: failure_at(events),
        headline: None,
    }
}

/// Compares `run` (its events `a`, oldest first) with `base` (events `b`).
pub fn diff(run: &RunSummary, a: &[Envelope], base: &RunSummary, b: &[Envelope]) -> RunDiff {
    let sa = steps(a);
    let sb = steps(b);
    let group = |s: &[Step<'_>]| {
        let mut order: Vec<String> = Vec::new();
        let mut map: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, st) in s.iter().enumerate() {
            map.entry(st.key.clone())
                .or_insert_with(|| {
                    order.push(st.key.clone());
                    Vec::new()
                })
                .push(i);
        }
        (order, map)
    };
    let (order_a, ga) = group(&sa);
    let (order_b, gb) = group(&sb);
    // Where the failed run stopped, in the passing run's order: the furthest step of the
    // passing run the failed one also took. Steps after it are counted, not listed.
    let cutoff = order_b.iter().rposition(|k| ga.contains_key(k)).unwrap_or(0);
    let failed_early = run.errors > 0;
    let mut items = Vec::new();
    let mut later = 0;

    for key in &order_a {
        let ia = &ga[key];
        let first = &sa[ia[0]];
        let Some(ib) = gb.get(key) else {
            let (score, shown) = match first.area {
                "log" => {
                    let warn = ia.iter().any(|&i| sa[i].e.level() >= Level::Warn);
                    (if warn { 70 } else { 30 }, LOGGED.to_owned())
                }
                "sql" => (if ia.iter().any(|&i| sa[i].e.level() >= Level::Error) { 95 } else { 45 }, rows_and_bindings(first.e)),
                "http" => (50, status(first.e)),
                "value" => (40, value(first.e)),
                _ => (15, timing(first.e)),
            };
            let shown = if ia.len() > 1 { format!("{shown}; {}×", ia.len()) } else { shown };
            items.push(DiffItem { area: area_name(first.area), what: what_of(first), run: Some(shown), base: None, id: Some(first.e.id.clone()), score });
            continue;
        };
        compare(&sa, ia, &sb, ib, &mut items);
    }
    for (pos, key) in order_b.iter().enumerate() {
        if ga.contains_key(key) {
            continue;
        }
        if failed_early && pos > cutoff {
            later += 1;
            continue;
        }
        let ib = &gb[key];
        let first = &sb[ib[0]];
        let (score, shown) = match first.area {
            "log" => (25, LOGGED.to_owned()),
            "sql" => (45, rows_and_bindings(first.e)),
            "http" => (50, status(first.e)),
            "value" => (40, value(first.e)),
            _ => (15, timing(first.e)),
        };
        let shown = if ib.len() > 1 { format!("{shown}; {}×", ib.len()) } else { shown };
        items.push(DiffItem { area: area_name(first.area), what: what_of(first), run: None, base: Some(shown), id: Some(first.e.id.clone()), score });
    }
    // The whole run: slower only (a failed run that stopped early is shorter, which says nothing).
    let (ra, rb) = (RunRef::of(run, a), RunRef::of(base, b));
    if let (Some(x), Some(y)) = (ra.duration_ms, rb.duration_ms)
        && x >= y * TIMING_RATIO
        && x - y >= TIMING_MIN_MS
    {
        items.push(DiffItem { area: "timing", what: "the whole run".into(), run: Some(fmt_ms(x)), base: Some(fmt_ms(y)), id: None, score: 22 });
    }
    // Stable order: most telling first, then run order (the sort is stable).
    items.sort_by_key(|x| std::cmp::Reverse(x.score));
    let more = items.len().saturating_sub(MAX_ITEMS);
    items.truncate(MAX_ITEMS);
    let headline = items.first().map(|i| i.line(60));
    RunDiff {
        run: ra,
        base: Some(rb),
        same: identity(run),
        base_is: Some(if base.first < run.first { "before" } else { "after" }),
        why: None,
        items,
        more,
        later,
        failure: failure_at(a),
        headline,
    }
}

fn area_name(a: &'static str) -> &'static str {
    if a == "measure" { "timing" } else { a }
}

fn what_of(s: &Step<'_>) -> String {
    clip(&s.what, 160)
}

fn value(e: &Envelope) -> String {
    clip(&e.payload.get("value").map(compact).unwrap_or_default(), 120)
}

fn status(e: &Envelope) -> String {
    match e.payload.get("status") {
        Some(s) if !s.is_null() => compact(s),
        _ => e.payload.get("error").map(compact).map_or_else(|| "no status".into(), |x| clip(&x, 60)),
    }
}

fn timing(e: &Envelope) -> String {
    ms(e).map(fmt_ms).unwrap_or_default()
}

fn fmt_ms(x: f64) -> String {
    if x >= 1000.0 { format!("{:.1} s", x / 1000.0) } else { format!("{} ms", x.round()) }
}

fn bindings(e: &Envelope) -> Option<String> {
    e.payload.get("bindings").filter(|b| b.as_array().is_some_and(|a| !a.is_empty())).map(|b| clip(&b.to_string(), 80))
}

fn rows(e: &Envelope) -> Option<i64> {
    e.payload.get("rows").and_then(Value::as_i64)
}

fn rows_and_bindings(e: &Envelope) -> String {
    let mut parts = Vec::new();
    if let Some(b) = bindings(e) {
        parts.push(b);
    }
    if let Some(r) = rows(e) {
        parts.push(format!("{r} row{}", if r == 1 { "" } else { "s" }));
    }
    if e.level() >= Level::Error {
        parts.push("failed".into());
    }
    if parts.is_empty() { "ran".into() } else { parts.join(", ") }
}

/// The same step in both runs: what changed between its occurrences.
fn compare(sa: &[Step<'_>], ia: &[usize], sb: &[Step<'_>], ib: &[usize], items: &mut Vec<DiffItem>) {
    let first = &sa[ia[0]];
    let what = what_of(first);
    let area = area_name(first.area);
    let nth = |i: usize, n: usize| if n > 1 { format!(" ({} of {n})", ordinal(i)) } else { String::new() };
    match first.area {
        "value" => {
            let va: Vec<String> = ia.iter().map(|&i| value(sa[i].e)).collect();
            let vb: Vec<String> = ib.iter().map(|&i| value(sb[i].e)).collect();
            if let Some(i) = (0..va.len().min(vb.len())).find(|&i| va[i] != vb[i]) {
                items.push(DiffItem { area, what: format!("{what}{}", nth(i, va.len())), run: Some(va[i].clone()), base: Some(vb[i].clone()), id: Some(sa[ia[i]].e.id.clone()), score: 80 });
            } else if va.len() != vb.len() {
                items.push(DiffItem { area, what, run: Some(format!("{}×", va.len())), base: Some(format!("{}×", vb.len())), id: Some(first.e.id.clone()), score: 35 });
            }
        }
        "sql" => {
            // An error here is the most telling of all; then row counts, then bindings.
            if let Some(&i) = ia.iter().find(|&&i| sa[i].e.level() >= Level::Error) {
                let msg = sa[i].e.payload.get("error").map(compact).unwrap_or_else(|| "failed".into());
                items.push(DiffItem { area, what: what.clone(), run: Some(clip(&format!("failed: {msg}"), 120)), base: Some(rows_and_bindings(sb[ib[0]].e)), id: Some(sa[i].e.id.clone()), score: 95 });
                return;
            }
            let n = ia.len().min(ib.len());
            let rows_at = (0..n).find(|&i| rows(sa[ia[i]].e).is_some() && rows(sb[ib[i]].e).is_some() && rows(sa[ia[i]].e) != rows(sb[ib[i]].e));
            let binds_at = (0..n).find(|&i| bindings(sa[ia[i]].e) != bindings(sb[ib[i]].e));
            if let Some(i) = rows_at {
                let (ra, rb) = (rows(sa[ia[i]].e).unwrap_or(0), rows(sb[ib[i]].e).unwrap_or(0));
                let (x, y) = (sa[ia[i]].e, sb[ib[i]].e);
                let with = |e: &Envelope, r: i64| match bindings(e) {
                    Some(b) if binds_at == Some(i) => format!("{r} row{} with {b}", if r == 1 { "" } else { "s" }),
                    _ => format!("{r} row{}", if r == 1 { "" } else { "s" }),
                };
                // None against some is the classic "the lookup found nothing".
                let score = if (ra == 0) != (rb == 0) { 90 } else { 60 };
                items.push(DiffItem { area, what: format!("{what}{}", nth(i, ia.len())), run: Some(with(x, ra)), base: Some(with(y, rb)), id: Some(x.id.clone()), score });
            } else if let Some(i) = binds_at {
                items.push(DiffItem {
                    area,
                    what: format!("{what}{}", nth(i, ia.len())),
                    run: Some(bindings(sa[ia[i]].e).unwrap_or_else(|| "no bindings".into())),
                    base: Some(bindings(sb[ib[i]].e).unwrap_or_else(|| "no bindings".into())),
                    id: Some(sa[ia[i]].e.id.clone()),
                    score: 75,
                });
            }
            if ia.len() != ib.len() && rows_at.is_none() && binds_at.is_none() {
                items.push(DiffItem { area, what: what.clone(), run: Some(format!("ran {}×", ia.len())), base: Some(format!("ran {}×", ib.len())), id: Some(first.e.id.clone()), score: 35 });
            }
            timing_item(sa, ia, sb, ib, &what, items);
        }
        "http" => {
            let n = ia.len().min(ib.len());
            if let Some(i) = (0..n).find(|&i| status(sa[ia[i]].e) != status(sb[ib[i]].e)) {
                let s = status(sa[ia[i]].e);
                let bad = s.parse::<u16>().map_or(true, |c| c >= 400);
                items.push(DiffItem { area, what: format!("{what}{}", nth(i, ia.len())), run: Some(s), base: Some(status(sb[ib[i]].e)), id: Some(sa[ia[i]].e.id.clone()), score: if bad { 90 } else { 55 } });
            } else if ia.len() != ib.len() {
                items.push(DiffItem { area, what: what.clone(), run: Some(format!("{}×", ia.len())), base: Some(format!("{}×", ib.len())), id: Some(first.e.id.clone()), score: 35 });
            }
            timing_item(sa, ia, sb, ib, &what, items);
        }
        "measure" => timing_item(sa, ia, sb, ib, &what, items),
        _ => {}
    }
}

/// The step's total time in each run, when it changed a lot.
fn timing_item(sa: &[Step<'_>], ia: &[usize], sb: &[Step<'_>], ib: &[usize], what: &str, items: &mut Vec<DiffItem>) {
    let sum = |s: &[Step<'_>], idx: &[usize]| -> Option<f64> {
        let v: Vec<f64> = idx.iter().filter_map(|&i| ms(s[i].e)).collect();
        (!v.is_empty()).then(|| v.iter().sum())
    };
    let (Some(x), Some(y)) = (sum(sa, ia), sum(sb, ib)) else { return };
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    if hi - lo >= TIMING_MIN_MS && hi >= lo.max(1.0) * TIMING_RATIO {
        items.push(DiffItem { area: "timing", what: clip(what, 160), run: Some(fmt_ms(x)), base: Some(fmt_ms(y)), id: Some(sa[ia[0]].e.id.clone()), score: 20 });
    }
}

impl RunDiff {
    /// The diff as a few lines an agent reads: what was compared, then one line per item.
    pub fn text(&self, max_items: usize) -> String {
        let mut out = String::new();
        let when = |r: &RunRef| r.first.get(11..19).unwrap_or(&r.first).to_owned();
        let Some(b) = &self.base else {
            out.push_str(&format!("run {} ({}): {}\n", self.run.run, self.same.as_deref().unwrap_or(&self.run.kind), self.why.as_deref().unwrap_or("no passing run to compare with")));
            if let Some(f) = &self.failure {
                out.push_str(&failure_line(f));
            }
            return out;
        };
        let rel = match self.base_is {
            Some("after") => "the next passing run",
            Some("asked") => "run",
            _ => "the last passing run",
        };
        let branch = match (&self.run.branch, &b.branch) {
            (x, y) if x != y => format!(", branch {}", y.as_deref().unwrap_or("main checkout")),
            _ => String::new(),
        };
        out.push_str(&format!(
            "run {} ({} error{}, {}) vs {rel} {} ({}{branch}), same {}\n",
            self.run.run,
            self.run.errors,
            if self.run.errors == 1 { "" } else { "s" },
            when(&self.run),
            b.run,
            when(b),
            self.same.as_deref().unwrap_or("thing")
        ));
        if self.items.is_empty() {
            out.push_str("no difference in values, SQL, HTTP calls, logs or timings\n");
        }
        for i in self.items.iter().take(max_items) {
            out.push_str(&i.line(70));
            out.push('\n');
        }
        let hidden = self.items.len().saturating_sub(max_items) + self.more;
        if hidden > 0 {
            out.push_str(&format!("… {hidden} more differences\n"));
        }
        if self.later > 0 {
            out.push_str(&format!("{} later steps of the passing run did not happen here (this run stopped)\n", self.later));
        }
        if let Some(f) = &self.failure {
            out.push_str(&failure_line(f));
        }
        out
    }
}

fn failure_line(f: &FailureAt) -> String {
    match &f.values {
        Some(v) => format!("failed with {}: values {v}\n", clip(&f.title, 100)),
        None => format!("failed with {}{}\n", clip(&f.title, 100), f.at.as_deref().map(|a| format!(" at {a}")).unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, kind: &str, first: &str, errors: u64, f: impl FnOnce(&mut RunSummary)) -> RunSummary {
        let mut r = RunSummary { run: id.into(), project: "shop".into(), first: first.into(), last: first.into(), events: 5, errors, kind: kind.into(), ..Default::default() };
        f(&mut r);
        r
    }

    fn ev(json: serde_json::Value) -> Envelope {
        let mut base = serde_json::json!({"v": 1, "id": "x", "ts": "2026-11-29T10:00:00Z", "run": "r", "project": "shop", "kind": "core.log", "payload": {}});
        if let (Some(b), Some(o)) = (base.as_object_mut(), json.as_object()) {
            for (k, v) in o {
                b.insert(k.clone(), v.clone());
            }
        }
        serde_json::from_value(base).expect("envelope")
    }

    #[test]
    fn same_thing_per_run_kind() {
        let req = |name: &str| run("a", "request", "t", 0, |r| r.name = Some(name.into()));
        assert_eq!(identity(&req("POST /orders/771/pay")), Some("request POST /orders/:id/pay".into()));
        assert_eq!(identity(&req("POST /orders/9/pay?x=1")), identity(&req("POST /orders/771/pay")));
        assert_eq!(identity(&req("GET /orders/o2/invoice")), Some("request GET /orders/:id/invoice".into()));
        assert_eq!(identity(&req("GET /api/v2/users/42")), Some("request GET /api/v2/users/:id".into()));
        assert_ne!(identity(&req("GET /orders/9")), identity(&req("POST /orders/9")));
        let test = |name: &str| run("t", "test", "t", 0, |r| r.name = Some(name.into()));
        assert_eq!(identity(&test("pytest: 2 failed, 41 passed in 3.2 s")), Some("test pytest".into()));
        assert_eq!(test_counts("pytest: 2 failed, 41 passed, 1 skipped in 3.2 s"), Some(("pytest".into(), 44)));
        let script = |file: &str, name: Option<&str>| run("s", "script", "t", 0, |r| {
            r.file = Some(file.into());
            r.name = name.map(str::to_owned);
        });
        assert_eq!(identity(&script("/app/import.py", Some("batch 12"))), identity(&script("/app/import.py", Some("batch 7"))));
        assert_ne!(identity(&script("/app/import.py", None)), identity(&script("/app/export.py", None)));
        assert_eq!(identity(&run("b", "browser", "t", 0, |r| r.file = Some("http://localhost:5173/cart/42?x".into()))), Some("browser localhost:5173/cart/:id".into()));
        assert_eq!(identity(&run("g", "agent", "t", 0, |_| {})), None);
    }

    #[test]
    fn base_is_the_newest_earlier_pass_else_the_next_one() {
        let named = |id: &str, first: &str, errors: u64| run(id, "request", first, errors, |r| r.name = Some("POST /checkout".into()));
        let other = run("o", "request", "2026-11-29T09:59:00Z", 0, |r| r.name = Some("GET /cart".into()));
        let runs = vec![
            named("p1", "2026-11-29T09:00:00Z", 0),
            named("p2", "2026-11-29T09:30:00Z", 0),
            named("f0", "2026-11-29T09:40:00Z", 1),
            other,
            named("f1", "2026-11-29T10:00:00Z", 2),
            named("p3", "2026-11-29T10:10:00Z", 0),
            named("p4", "2026-11-29T10:20:00Z", 0),
        ];
        assert_eq!(find_base(&runs[4], &runs).map(|r| r.run.as_str()), Some("p2"));
        let early = named("f", "2026-11-29T08:00:00Z", 1);
        assert_eq!(find_base(&early, &runs).map(|r| r.run.as_str()), Some("p1"));
        let lone = run("x", "request", "2026-11-29T10:00:00Z", 1, |r| r.name = Some("DELETE /x".into()));
        assert_eq!(find_base(&lone, &runs), None);
    }

    #[test]
    fn test_runs_prefer_one_of_the_same_size() {
        let t = |id: &str, first: &str, name: &str, errors: u64| run(id, "test", first, errors, |r| r.name = Some(name.into()));
        let runs = vec![
            t("whole", "2026-11-29T09:50:00Z", "pytest: 120 passed in 9 s", 0),
            t("file", "2026-11-29T09:00:00Z", "pytest: 4 passed in 1 s", 0),
            t("fail", "2026-11-29T10:00:00Z", "pytest: 1 failed, 3 passed in 1 s", 1),
        ];
        assert_eq!(find_base(&runs[2], &runs).map(|r| r.run.as_str()), Some("file"));
    }

    #[test]
    fn sql_shapes_ignore_values() {
        assert_eq!(sql_shape("SELECT * FROM t WHERE id = 42"), sql_shape("select * FROM t WHERE id = 7").replace("select", "SELECT"));
        assert_eq!(sql_shape("SELECT *  FROM t\n WHERE code = 'a''b' AND x IN (1, 2, 3)"), "SELECT * FROM t WHERE code = ? AND x IN (?)");
        assert_eq!(sql_shape("INSERT INTO t VALUES ($1, $2), ($3, $4);"), "INSERT INTO t VALUES (?)");
        assert_eq!(sql_shape("UPDATE t SET a = :a WHERE id = ?"), "UPDATE t SET a = ? WHERE id = ?");
    }

    #[test]
    fn diff_names_what_changed_most_telling_first() {
        use serde_json::json;
        let failed = run("f", "request", "2026-11-29T10:00:00Z", 1, |r| r.name = Some("POST /checkout".into()));
        let good = run("g", "request", "2026-11-29T09:00:00Z", 0, |r| r.name = Some("POST /checkout".into()));
        let a = vec![
            ev(json!({"id": "a1", "kind": "core.value", "meta": {"label": "coupon"}, "origin": {"file": "/app/cart.py", "line": 12}, "payload": {"value": "SUMMER"}})),
            ev(json!({"id": "a2", "kind": "sql.query", "payload": {"sql": "SELECT * FROM coupons WHERE code = ?", "bindings": ["SUMMER"], "rows": 0, "duration_ms": 900}})),
            ev(json!({"id": "a3", "kind": "core.log", "meta": {"level": "warn"}, "payload": {"message": "coupon SUMMER not found"}})),
            ev(json!({"id": "a4", "kind": "http.request", "payload": {"method": "post", "url": "https://pay.example/v1/charges/ch_1", "status": 402}})),
            ev(json!({"id": "a5", "kind": "core.exception", "meta": {"level": "error"}, "payload": {"class": "KeyError", "message": "'total'", "frames": [{"file": "/app/cart.py", "line": 40, "vars": {"coupon": "None"}}]}})),
        ];
        let b = vec![
            ev(json!({"id": "b1", "kind": "core.value", "meta": {"label": "coupon"}, "origin": {"file": "/app/cart.py", "line": 12}, "payload": {"value": "summer"}})),
            ev(json!({"id": "b2", "kind": "sql.query", "payload": {"sql": "SELECT * FROM coupons WHERE code = ?", "bindings": ["summer"], "rows": 1, "duration_ms": 3}})),
            ev(json!({"id": "b4", "kind": "http.request", "payload": {"method": "POST", "url": "https://pay.example/v1/charges/ch_9", "status": 200}})),
            ev(json!({"id": "b5", "kind": "sql.query", "payload": {"sql": "INSERT INTO orders VALUES (1, 2)", "rows": 1}})),
            ev(json!({"id": "b6", "kind": "core.log", "payload": {"message": "order 18 saved"}})),
        ];
        let d = diff(&failed, &a, &good, &b);
        let areas: Vec<(&str, Option<&str>, Option<&str>)> = d.items.iter().map(|i| (i.area, i.run.as_deref(), i.base.as_deref())).collect();
        assert_eq!(areas[0], ("sql", Some("0 rows with [\"SUMMER\"]"), Some("1 row with [\"summer\"]")), "{areas:?}");
        assert_eq!(areas[1], ("http", Some("402"), Some("200")));
        assert_eq!(areas[2], ("value", Some("SUMMER"), Some("summer")));
        assert!(areas.contains(&("log", Some(LOGGED), None)));
        assert!(d.items.iter().any(|i| i.line(70) == "log coupon SUMMER not found: only in this run"));
        assert!(areas.iter().any(|a| a.0 == "timing" && a.1 == Some("900 ms")));
        // The passing run's steps after the point where this run stopped are counted, not listed.
        assert_eq!(d.later, 2);
        assert_eq!(d.base_is, Some("before"));
        assert!(d.headline.as_deref().is_some_and(|h| h.starts_with("sql SELECT * FROM coupons")), "{:?}", d.headline);
        assert!(d.failure.as_ref().and_then(|f| f.values.as_deref()).is_some_and(|v| v.contains("coupon=None")));
        let text = d.text(5);
        assert!(text.starts_with("run f (1 error, 10:00:00) vs the last passing run g (09:00:00), same request POST /checkout\n"), "{text}");
        assert!(text.len() < 900, "{} bytes:\n{text}", text.len());
    }

    #[test]
    fn identical_runs_differ_in_nothing() {
        use serde_json::json;
        let r = run("f", "script", "2026-11-29T10:00:00Z", 0, |r| r.file = Some("/a.py".into()));
        let a = vec![ev(json!({"kind": "sql.query", "payload": {"sql": "SELECT 1", "rows": 1, "duration_ms": 5}}))];
        let d = diff(&r, &a, &r, &a);
        assert!(d.items.is_empty() && d.later == 0 && d.headline.is_none());
        assert!(d.text(5).contains("no difference"));
    }
}
