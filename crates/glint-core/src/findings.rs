//! Findings: patterns in what Glint already stored that are worth a look though nothing failed.
//! Computed on read, no new capture. Glint is about what went wrong, not a profiler, so every
//! threshold is conservative: a missed finding costs less than a false one.
//!
//! - **N+1 queries**: one SQL shape ([`crate::diff::sql_shape`]) run at least
//!   [`N_PLUS_ONE_MIN`] times in one run with at least half as many different bindings: a query
//!   per row of an earlier result.
//! - **Slow SQL**: the newest run of a statement took at least [`SLOW_SQL_RATIO`] times its
//!   median over at least [`SLOW_SQL_SAMPLES`] earlier runs, and at least [`SLOW_SQL_MIN_MS`].
//! - **Slower**: the newest run of a request, job, script or test run
//!   ([`crate::diff::identity`]) took at least [`SLOWER_RATIO`] times the median of its
//!   [`SLOWER_SAMPLES`] or more earlier runs, and at least [`SLOWER_MIN_MS`] longer.
//! - **Flaky**: the same test (by runner, test count and name) or the same request, job or
//!   script, in the same checkout (worktree), went from passing to failing and back (two flips
//!   or more, at least two failures) with no code change in between: no agent edited a file of
//!   the project in that time, and none of the files its failures name changed since. When no
//!   such file can be read, it is not called flaky.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use glint_protocol::Envelope;
use serde::Serialize;
use serde_json::Value;

use crate::RunSummary;
use crate::diff::{identity, passed, sql_shape, test_counts};

pub const N_PLUS_ONE_MIN: usize = 10;
pub const SLOW_SQL_SAMPLES: usize = 10;
pub const SLOW_SQL_RATIO: f64 = 5.0;
pub const SLOW_SQL_MIN_MS: f64 = 250.0;
pub const SLOWER_SAMPLES: usize = 5;
pub const SLOWER_RATIO: f64 = 3.0;
pub const SLOWER_MIN_MS: f64 = 500.0;
pub const FLAKY_FLIPS: usize = 2;
/// How far back findings look.
pub const DAYS: i64 = 7;

/// One finding.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// `n_plus_one`, `slow_sql`, `slower` or `flaky`.
    pub kind: &'static str,
    pub title: String,
    /// Where and how often, one short line.
    pub detail: String,
    /// The newest run it was seen in.
    pub run: String,
    /// An event to open: the query, the run's root, the newest failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// When it was last seen.
    pub last: String,
    /// Runs it was seen in.
    pub runs: u64,
}

/// What findings are computed from: one project's recent runs and some of their events.
pub struct Input<'a> {
    pub runs: &'a [RunSummary],
    /// `sql.query` events.
    pub sql: &'a [Envelope],
    /// Root `core.measure` events (a run's own duration).
    pub roots: &'a [Envelope],
    /// Failure events (for failing tests' names and the files a failure names).
    pub failures: &'a [Envelope],
    /// When a coding agent edited a file of the project.
    pub edits: &'a [DateTime<Utc>],
    /// A file's last modification, when it can be read.
    pub modified: &'a dyn Fn(&str) -> Option<DateTime<Utc>>,
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_owned() } else { format!("{}…", s.chars().take(n.saturating_sub(1)).collect::<String>()) }
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn fmt_ms(x: f64) -> String {
    if x >= 1000.0 { format!("{:.1} s", x / 1000.0) } else { format!("{} ms", x.round()) }
}

fn ms(e: &Envelope) -> Option<f64> {
    e.payload.get("duration_ms").and_then(Value::as_f64)
}

fn label(r: &RunSummary) -> String {
    identity(r).map(|i| i.split_once(' ').map_or(i.clone(), |(_, rest)| rest.to_owned())).unwrap_or_else(|| r.run.clone())
}

/// Every finding, newest first.
pub fn findings(i: &Input<'_>) -> Vec<Finding> {
    let by_run: HashMap<&str, &RunSummary> = i.runs.iter().map(|r| (r.run.as_str(), r)).collect();
    let mut out = Vec::new();
    n_plus_one(i, &by_run, &mut out);
    slow_sql(i, &by_run, &mut out);
    slower(i, &mut out);
    flaky(i, &mut out);
    out.sort_by(|a, b| b.last.cmp(&a.last));
    out
}

fn n_plus_one(i: &Input<'_>, by_run: &HashMap<&str, &RunSummary>, out: &mut Vec<Finding>) {
    // (shape) → per run: count, distinct values, newest event
    let mut per: HashMap<(String, &str), (usize, HashSet<String>, &Envelope)> = HashMap::new();
    for e in i.sql {
        let Some(sql) = e.payload.get("sql").and_then(Value::as_str) else { continue };
        let shape = sql_shape(sql);
        if !shape.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("select")) {
            continue;
        }
        let what = e.payload.get("bindings").map_or_else(|| sql.to_owned(), Value::to_string);
        let slot = per.entry((shape, e.run.as_str())).or_insert_with(|| (0, HashSet::new(), e));
        slot.0 += 1;
        slot.1.insert(what);
        if e.ts >= slot.2.ts {
            slot.2 = e;
        }
    }
    let mut by_shape: BTreeMap<String, Vec<(usize, &Envelope)>> = BTreeMap::new();
    for ((shape, _), (n, distinct, e)) in per {
        if n >= N_PLUS_ONE_MIN && distinct.len() * 2 >= n {
            by_shape.entry(shape).or_default().push((n, e));
        }
    }
    for (shape, mut hits) in by_shape {
        hits.sort_by_key(|h| std::cmp::Reverse(h.1.ts));
        let (n, e) = hits[0];
        let r = by_run.get(e.run.as_str());
        let in_what = r.map(|r| format!(" in {}", label(r))).unwrap_or_default();
        let more = if hits.len() > 1 { format!(", {} runs", hits.len()) } else { String::new() };
        out.push(Finding {
            kind: "n_plus_one",
            title: format!("{} ran {n} times in one run", clip(&shape, 90)),
            detail: format!("the same query with {n} different values{in_what}{more}: one query per row of an earlier result"),
            run: e.run.clone(),
            id: Some(e.id.clone()),
            last: e.ts.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            runs: hits.len() as u64,
        });
    }
}

fn slow_sql(i: &Input<'_>, by_run: &HashMap<&str, &RunSummary>, out: &mut Vec<Finding>) {
    // shape → (run, slowest occurrence in it), oldest first
    let mut per: HashMap<String, Vec<(f64, &Envelope)>> = HashMap::new();
    let mut seen: HashMap<(String, &str), usize> = HashMap::new();
    let mut sorted: Vec<&Envelope> = i.sql.iter().collect();
    sorted.sort_by_key(|e| e.ts);
    for e in sorted {
        let (Some(sql), Some(d)) = (e.payload.get("sql").and_then(Value::as_str), ms(e)) else { continue };
        let shape = sql_shape(sql);
        let list = per.entry(shape.clone()).or_default();
        match seen.get(&(shape.clone(), e.run.as_str())) {
            Some(&k) => {
                if d > list[k].0 {
                    list[k] = (d, e);
                }
            }
            None => {
                seen.insert((shape, e.run.as_str()), list.len());
                list.push((d, e));
            }
        }
    }
    for (shape, list) in per {
        let Some((&(d, e), earlier)) = list.split_last() else { continue };
        if earlier.len() < SLOW_SQL_SAMPLES {
            continue;
        }
        let mut v: Vec<f64> = earlier.iter().map(|x| x.0).collect();
        let m = median(&mut v);
        if d >= SLOW_SQL_MIN_MS && d >= m.max(1.0) * SLOW_SQL_RATIO {
            let in_what = by_run.get(e.run.as_str()).map(|r| format!(" in {}", label(r))).unwrap_or_default();
            out.push(Finding {
                kind: "slow_sql",
                title: format!("{} took {}", clip(&shape, 90), fmt_ms(d)),
                detail: format!("usually {} (median of {} runs){in_what}", fmt_ms(m), earlier.len()),
                run: e.run.clone(),
                id: Some(e.id.clone()),
                last: e.ts.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                runs: 1,
            });
        }
    }
}

/// Runs of the same thing in the same checkout, oldest first.
fn same_things(runs: &[RunSummary]) -> BTreeMap<String, Vec<&RunSummary>> {
    let mut out: BTreeMap<String, Vec<&RunSummary>> = BTreeMap::new();
    for r in runs {
        if let Some(id) = identity(r) {
            out.entry(format!("{id}\u{1}{}", r.worktree.as_deref().unwrap_or(""))).or_default().push(r);
        }
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.first.cmp(&b.first));
    }
    out
}

fn slower(i: &Input<'_>, out: &mut Vec<Finding>) {
    let roots: HashMap<&str, (f64, &str)> = i.roots.iter().filter(|e| e.parent.is_none()).filter_map(|e| ms(e).map(|d| (e.run.as_str(), (d, e.id.as_str())))).collect();
    for runs in same_things(i.runs).values() {
        let dur = |r: &RunSummary| roots.get(r.run.as_str()).map(|x| x.0).or_else(|| crate::diff::duration(r, &[]));
        let Some((last, earlier)) = runs.split_last() else { continue };
        let Some(d) = dur(last) else { continue };
        let mut v: Vec<f64> = earlier.iter().rev().take(20).filter_map(|r| dur(r)).collect();
        if v.len() < SLOWER_SAMPLES {
            continue;
        }
        let n = v.len();
        let m = median(&mut v);
        if d >= m.max(1.0) * SLOWER_RATIO && d - m >= SLOWER_MIN_MS {
            out.push(Finding {
                kind: "slower",
                title: format!("{} took {}", clip(&label(last), 90), fmt_ms(d)),
                detail: format!("its median over the {n} runs before was {}", fmt_ms(m)),
                run: last.run.clone(),
                id: roots.get(last.run.as_str()).map(|x| x.1.to_owned()).or_else(|| Some(last.last_id.clone())),
                last: last.last.clone(),
                runs: 1,
            });
        }
    }
}

/// How many times a pass/fail sequence changed state.
pub fn flips(seq: &[bool]) -> usize {
    seq.windows(2).filter(|w| w[0] != w[1]).count()
}

fn files_of<'a>(e: &'a Envelope, out: &mut HashSet<&'a str>) {
    if let Some(f) = e.origin.file.as_deref() {
        out.insert(f);
    }
    if let Some(f) = e.payload.pointer("/test/file").and_then(Value::as_str) {
        out.insert(f);
    }
    for f in e.payload.get("frames").and_then(Value::as_array).into_iter().flatten() {
        if f.get("vendor") != Some(&Value::Bool(true))
            && let Some(file) = f.get("file").and_then(Value::as_str)
        {
            out.insert(file);
        }
    }
}

/// No code change from `t0` on: no agent edit after it, every file read unchanged since, and at
/// least one file read.
fn unchanged_since(i: &Input<'_>, t0: DateTime<Utc>, files: &HashSet<&str>) -> bool {
    if i.edits.iter().any(|t| *t > t0) {
        return false;
    }
    let mut read = 0;
    for f in files {
        if let Some(m) = (i.modified)(f) {
            read += 1;
            if m > t0 {
                return false;
            }
        }
    }
    read > 0
}

fn ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Utc))
}

fn flaky(i: &Input<'_>, out: &mut Vec<Finding>) {
    let mut fails_in: HashMap<&str, Vec<&Envelope>> = HashMap::new();
    for e in i.failures {
        fails_in.entry(e.run.as_str()).or_default().push(e);
    }
    for runs in same_things(i.runs).values() {
        if runs.len() < 3 {
            continue;
        }
        if runs[0].kind == "test" {
            // Per test: failing in a run where it is named, passing in a run of the same size
            // where it is not.
            let mut by_size: BTreeMap<u64, Vec<&RunSummary>> = BTreeMap::new();
            for r in runs {
                if let Some((_, n)) = r.name.as_deref().and_then(test_counts) {
                    by_size.entry(n).or_default().push(r);
                }
            }
            for same in by_size.values() {
                let mut names: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
                for r in same {
                    for e in fails_in.get(r.run.as_str()).into_iter().flatten() {
                        if let Some(n) = e.payload.pointer("/test/name").and_then(Value::as_str) {
                            names.insert(n);
                        }
                    }
                }
                for name in &names {
                    let failing = |r: &RunSummary| fails_in.get(r.run.as_str()).into_iter().flatten().any(|e| e.payload.pointer("/test/name").and_then(Value::as_str) == Some(*name));
                    let seq: Vec<bool> = same.iter().map(|r| !failing(r)).collect();
                    report_flaky(i, same, &seq, &fails_in, |e| e.payload.pointer("/test/name").and_then(Value::as_str) == Some(*name), &format!("test {name}"), out);
                }
            }
        } else {
            let seq: Vec<bool> = runs.iter().map(|r| passed(r)).collect();
            report_flaky(i, runs, &seq, &fails_in, |_| true, &label(runs[0]), out);
        }
    }
}

fn report_flaky(
    i: &Input<'_>,
    runs: &[&RunSummary],
    seq: &[bool],
    fails_in: &HashMap<&str, Vec<&Envelope>>,
    mine: impl Fn(&Envelope) -> bool,
    what: &str,
    out: &mut Vec<Finding>,
) {
    let failed = seq.iter().filter(|p| !**p).count();
    if failed < 2 || failed == seq.len() || flips(seq) < FLAKY_FLIPS {
        return;
    }
    // The span from the first failure's preceding pass (or the first failure) to the newest run.
    let first_fail = seq.iter().position(|p| !p).unwrap_or(0);
    let start = first_fail.saturating_sub(1);
    let Some(t0) = ts(&runs[start].first) else { return };
    let mut files = HashSet::new();
    let mut newest: Option<&Envelope> = None;
    for r in &runs[start..] {
        if let Some(f) = r.file.as_deref() {
            files.insert(f);
        }
        for e in fails_in.get(r.run.as_str()).into_iter().flatten().filter(|e| mine(e)) {
            files_of(e, &mut files);
            if newest.is_none_or(|n| e.ts > n.ts) {
                newest = Some(e);
            }
        }
    }
    if !unchanged_since(i, t0, &files) {
        return;
    }
    let passes = seq.len() - failed;
    let last = runs[runs.len() - 1];
    out.push(Finding {
        kind: "flaky",
        title: format!("{} passed {passes} and failed {failed} times", clip(what, 100)),
        detail: format!("{} flips since {} with no code change in between", flips(seq), runs[start].first.get(..16).unwrap_or(&runs[start].first).replace('T', " ")),
        run: newest.map_or_else(|| last.run.clone(), |e| e.run.clone()),
        id: newest.map(|e| e.id.clone()),
        last: last.last.clone(),
        runs: seq.len() as u64,
    });
}

impl Finding {
    /// One line: `N+1: SELECT … ran 48 times in one run · in GET /orders/:id · id`.
    pub fn line(&self) -> String {
        let tag = match self.kind {
            "n_plus_one" => "N+1",
            "slow_sql" => "slow SQL",
            "slower" => "slower",
            "flaky" => "flaky",
            k => k,
        };
        format!("{tag}: {} · {} · run {}{}", self.title, self.detail, self.run, self.id.as_deref().map(|i| format!(" · {i}")).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(id: &str, run: &str, ts: &str, kind: &str, payload: Value) -> Envelope {
        serde_json::from_value(json!({"v": 1, "id": id, "ts": ts, "run": run, "project": "shop", "kind": kind, "payload": payload, "meta": if kind == "core.exception" { json!({"level": "error"}) } else { json!({}) }})).expect("envelope")
    }

    fn run(id: &str, minute: u32, errors: u64, name: &str) -> RunSummary {
        let t = format!("2026-11-29T10:{minute:02}:00.000Z");
        RunSummary { run: id.into(), project: "shop".into(), first: t.clone(), last: t, events: 3, errors, kind: crate::grouping::run_kind(&RunSummary { name: Some(name.into()), ..Default::default() }).into(), name: Some(name.into()), last_id: format!("{id}-last"), ..Default::default() }
    }

    fn input<'a>(runs: &'a [RunSummary], sql: &'a [Envelope], roots: &'a [Envelope], failures: &'a [Envelope], edits: &'a [DateTime<Utc>], modified: &'a dyn Fn(&str) -> Option<DateTime<Utc>>) -> Input<'a> {
        Input { runs, sql, roots, failures, edits, modified }
    }

    fn never(_: &str) -> Option<DateTime<Utc>> {
        ts("2026-01-01T00:00:00Z")
    }

    #[test]
    fn n_plus_one_needs_ten_runs_of_one_shape_with_different_values() {
        let runs = vec![run("r1", 0, 0, "GET /orders")];
        let mut sql: Vec<Envelope> = (0..12).map(|i| ev(&format!("s{i}"), "r1", "2026-11-29T10:00:01Z", "sql.query", json!({"sql": "SELECT * FROM items WHERE order_id = ?", "bindings": [i]}))).collect();
        let found = findings(&input(&runs, &sql, &[], &[], &[], &never));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, "n_plus_one");
        assert!(found[0].title.starts_with("SELECT * FROM items WHERE order_id = ? ran 12 times"), "{}", found[0].title);
        assert!(found[0].detail.contains("in GET /orders"));
        // The same values again and again is not one query per row; nine is under the bar.
        sql.iter_mut().for_each(|e| e.payload["bindings"] = json!([1]));
        assert!(findings(&input(&runs, &sql, &[], &[], &[], &never)).is_empty());
        let nine: Vec<Envelope> = (0..9).map(|i| ev(&format!("s{i}"), "r1", "2026-11-29T10:00:01Z", "sql.query", json!({"sql": "SELECT * FROM items WHERE order_id = ?", "bindings": [i]}))).collect();
        assert!(findings(&input(&runs, &nine, &[], &[], &[], &never)).is_empty());
        // Writes are not N+1.
        let writes: Vec<Envelope> = (0..12).map(|i| ev(&format!("w{i}"), "r1", "2026-11-29T10:00:01Z", "sql.query", json!({"sql": "INSERT INTO log VALUES (?)", "bindings": [i]}))).collect();
        assert!(findings(&input(&runs, &writes, &[], &[], &[], &never)).is_empty());
    }

    #[test]
    fn slow_sql_against_its_own_median() {
        let mk = |n: usize, last_ms: f64| -> Vec<Envelope> {
            (0..n).map(|i| ev(&format!("q{i}"), &format!("r{i}"), &format!("2026-11-29T10:{i:02}:00Z"), "sql.query", json!({"sql": "SELECT * FROM t WHERE id = ?", "duration_ms": if i + 1 == n { last_ms } else { 20.0 }}))).collect()
        };
        let none: Vec<RunSummary> = Vec::new();
        let found = findings(&input(&none, &mk(11, 400.0), &[], &[], &[], &never));
        assert_eq!(found.iter().map(|f| f.kind).collect::<Vec<_>>(), ["slow_sql"]);
        assert!(found[0].title.ends_with("took 400 ms") && found[0].detail.starts_with("usually 20 ms"));
        // Too few earlier samples, or not slow enough in absolute terms (5x of 20 ms is 100 ms).
        assert!(findings(&input(&none, &mk(10, 400.0), &[], &[], &[], &never)).is_empty());
        assert!(findings(&input(&none, &mk(11, 200.0), &[], &[], &[], &never)).is_empty());
    }

    #[test]
    fn slower_than_its_recent_median() {
        let runs: Vec<RunSummary> = (0..6).map(|i| run(&format!("r{i}"), i, 0, "GET /report")).collect();
        let roots = |last: f64| -> Vec<Envelope> {
            (0..6).map(|i| ev(&format!("m{i}"), &format!("r{i}"), "2026-11-29T10:00:00Z", "core.measure", json!({"name": "GET /report", "duration_ms": if i == 5 { last } else { 200.0 }}))).collect()
        };
        let r = roots(1200.0);
        let found = findings(&input(&runs, &[], &r, &[], &[], &never));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].kind, found[0].run.as_str(), found[0].id.as_deref()), ("slower", "r5", Some("m5")));
        assert!(found[0].title == "GET /report took 1.2 s" && found[0].detail.contains("200 ms"), "{found:?}");
        // Three times but only 400 ms more: not reported.
        let r = roots(600.0);
        assert!(findings(&input(&runs, &[], &r, &[], &[], &never)).is_empty());
        // Four earlier runs are too few to know what usual is.
        let r = roots(1200.0);
        assert!(findings(&input(&runs[1..], &[], &r, &[], &[], &never)).is_empty());
    }

    #[test]
    fn flaky_needs_flips_and_no_code_change() {
        assert_eq!(flips(&[true, false, true, false]), 3);
        // pass, fail, pass, fail of one request with the same failing file.
        let runs: Vec<RunSummary> = [0, 1, 0, 1].iter().enumerate().map(|(i, e)| run(&format!("r{i}"), i as u32, *e, "POST /pay")).collect();
        let fails: Vec<Envelope> = runs
            .iter()
            .filter(|r| r.errors > 0)
            .map(|r| {
                let mut e = ev(&format!("{}-x", r.run), &r.run, &r.first, "core.exception", json!({"class": "Timeout", "message": "x"}));
                e.origin.file = Some("/app/pay.py".into());
                e
            })
            .collect();
        let found = findings(&input(&runs, &[], &[], &fails, &[], &never));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].kind, found[0].title.as_str(), found[0].id.as_deref()), ("flaky", "POST /pay passed 2 and failed 2 times", Some("r3-x")));
        // A file changed during that time, or an agent edited one: maybe it was fixed, not flaky.
        let later = |_: &str| ts("2026-11-29T10:02:00Z");
        assert!(findings(&input(&runs, &[], &[], &fails, &[], &later)).is_empty());
        let edit = [ts("2026-11-29T10:01:30Z").expect("ts")];
        assert!(findings(&input(&runs, &[], &[], &fails, &edit, &never)).is_empty());
        // No file could be read: not called flaky.
        let gone = |_: &str| None;
        assert!(findings(&input(&runs, &[], &[], &fails, &[], &gone)).is_empty());
        // Failing, then fixed for good: one flip.
        let fixed: Vec<RunSummary> = [1, 1, 0, 0].iter().enumerate().map(|(i, e)| run(&format!("r{i}"), i as u32, *e, "POST /pay")).collect();
        assert!(findings(&input(&fixed, &[], &[], &fails, &[], &never)).is_empty());
    }

    #[test]
    fn flaky_tests_are_per_test_name() {
        let runs: Vec<RunSummary> = (0..4)
            .map(|i| {
                let failed = i % 2 == 1;
                run(&format!("t{i}"), i, u64::from(failed), if failed { "pytest: 1 failed, 9 passed in 1.0 s" } else { "pytest: 10 passed in 1.0 s" })
            })
            .collect();
        let fails: Vec<Envelope> = ["t1", "t3"]
            .iter()
            .map(|r| ev(&format!("{r}-x"), r, "2026-11-29T10:03:00Z", "core.exception", json!({"class": "AssertionError", "message": "x", "test": {"name": "test_retry", "file": "/app/tests/test_net.py"}})))
            .collect();
        let found = findings(&input(&runs, &[], &[], &fails, &[], &never));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].title, "test test_retry passed 2 and failed 2 times");
    }
}
