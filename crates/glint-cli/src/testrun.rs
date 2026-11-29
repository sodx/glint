//! Test results that no SDK hook saw: JUnit XML files and a test command's own output.
//!
//! - `glint junit <file>…` sends the failing tests and a summary from JUnit XML (written by
//!   `pytest --junitxml`, jest-junit, vitest's junit reporter, PHPUnit's `--log-junit`, Playwright,
//!   Go's gotestsum, Gradle, …).
//! - `glint run -- <test command>` (`crate::run`) puts the command's events in one run and, when
//!   it ends, calls [`report`]: if Glint's runner hooks already reported (pytest, unittest, jest,
//!   vitest, mocha, node --test, PHPUnit), nothing more is sent; else JUnit XML files the command
//!   wrote are read; else the output's common FAIL lines and summary line are, as a last resort.
//!
//! Events: a failing test is a `core.exception` labelled "test failed" with `payload.test`
//! (`name`, `file`, `line`, `runner`); the run ends with a root `core.measure` named like
//! "pytest: 2 failed, 41 passed in 3.2 s" holding the counts in `payload.test`.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use regex::Regex;
use serde_json::{Value, json};

use crate::client::Client;
use crate::lines::{Base, strip_ansi};
use crate::stack;

pub const LABEL: &str = "test failed";

static LAST_CLASS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\S+:\d+: ([A-Z]\w*(?:Error|Exception|Failure))$").expect("regex"));

/// One failing test.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Failure {
    pub name: String,
    pub file: Option<String>,
    pub line: Option<u64>,
    pub class: Option<String>,
    pub message: String,
    pub text: String,
}

/// What a run counted.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Counts {
    pub failed: u64,
    pub errors: u64,
    /// Passed only on a retry (Playwright): not a failure.
    pub flaky: u64,
    pub passed: u64,
    pub skipped: u64,
    pub seconds: Option<f64>,
}

impl Counts {
    fn any(&self) -> bool {
        self.failed + self.errors + self.flaky + self.passed + self.skipped > 0
    }
}

// ---------------------------------------------------------------- events

pub fn failure_event(f: &Failure, runner: &str, base: &Base, root: Option<&Path>) -> Value {
    let parsed = stack::parse(&f.text);
    let mut frames = parsed.as_ref().map(|p| p.frames.clone()).unwrap_or_default();
    let file = f.file.as_deref().map(|p| absolute(p, root));
    for fr in &mut frames {
        if let Some(p) = fr["file"].as_str() {
            fr["file"] = json!(absolute(p, root));
        }
    }
    // The failing line in the test file, when the stack names it.
    let line = file
        .as_deref()
        .and_then(|file| frames.iter().find(|fr| fr["file"].as_str() == Some(file)).and_then(|fr| fr["line"].as_u64()))
        .or(f.line);
    if frames.is_empty()
        && let Some(file) = &file
    {
        frames.push(json!({ "file": file, "line": line.unwrap_or(0) }));
    }
    let mut class = f.class.clone().or_else(|| parsed.as_ref().map(|p| p.class.clone()));
    let mut message = if f.message.trim().is_empty() { parsed.as_ref().map_or_else(|| format!("{} failed", f.name), |p| p.message.clone()) } else { f.message.clone() };
    // "AssertionError: assert 40 == 42" as the message: the class is its head
    if class.is_none()
        && let Some(p) = stack::parse(&message)
    {
        class = Some(p.class);
        message = p.message;
    }
    // pytest's JUnit text ends with "tests/test_cart.py:9: AssertionError"
    if class.is_none() {
        class = f.text.lines().rev().find(|l| !l.trim().is_empty()).and_then(|l| LAST_CLASS.captures(l.trim())).map(|c| c[1].to_owned());
    }
    let class = class.unwrap_or_else(|| "TestFailure".into());
    let mut test = json!({ "name": f.name, "runner": runner });
    if let Some(file) = &file {
        test["file"] = json!(file);
    }
    if let Some(l) = line {
        test["line"] = json!(l);
    }
    let mut env = base.envelope("core.exception", json!({ "class": class, "message": message.chars().take(4000).collect::<String>(), "frames": frames, "test": test }));
    env["meta"]["label"] = json!(LABEL);
    env["meta"]["level"] = json!("error");
    if let Some(site) = frames.iter().find(|fr| fr.get("vendor").is_none()) {
        env["origin"]["file"] = site["file"].clone();
        env["origin"]["line"] = site["line"].clone();
    }
    env
}

pub fn summary_event(runner: &str, c: &Counts, base: &Base) -> Value {
    let parts: Vec<String> = [("failed", c.failed), ("errors", c.errors), ("flaky", c.flaky), ("passed", c.passed), ("skipped", c.skipped)]
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(k, n)| format!("{n} {k}"))
        .collect();
    let secs = c.seconds.unwrap_or(0.0);
    let name = format!("{runner}: {} in {secs:.1} s", if parts.is_empty() { "no tests".to_owned() } else { parts.join(", ") });
    let env = base.envelope(
        "core.measure",
        json!({ "name": name, "duration_ms": (secs * 1000.0).round(), "test": { "runner": runner, "failed": c.failed, "errors": c.errors, "flaky": c.flaky, "passed": c.passed, "skipped": c.skipped } }),
    );
    // No error level: the failing tests are the failures, the summary is not one more.
    env
}

fn absolute(p: &str, root: Option<&Path>) -> String {
    let path = Path::new(p);
    if path.is_absolute() || p.contains("://") {
        return p.to_owned();
    }
    root.map_or_else(|| p.to_owned(), |r| r.join(path).display().to_string())
}

// ---------------------------------------------------------------- JUnit XML

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let ent = rest.find(';').filter(|e| *e < 10).map(|end| (end, &rest[1..end]));
        let ch = ent.and_then(|(_, ent)| match ent {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        });
        match (ch, ent) {
            (Some(c), Some((end, _))) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

static ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).expect("regex"));

fn attrs(tag: &str) -> Vec<(String, String)> {
    ATTR.captures_iter(tag).map(|c| (c[1].to_owned(), unescape(c.get(2).or_else(|| c.get(3)).map_or("", |m| m.as_str())))).collect()
}

fn attr<'a>(a: &'a [(String, String)], k: &str) -> Option<&'a str> {
    a.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

/// Text inside an element, CDATA included.
fn inner_text(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while !rest.is_empty() {
        if let Some(i) = rest.find("<![CDATA[") {
            out.push_str(&unescape(&rest[..i]));
            let after = &rest[i + 9..];
            let end = after.find("]]>").unwrap_or(after.len());
            out.push_str(&after[..end]);
            rest = after.get(end + 3..).unwrap_or("");
        } else {
            out.push_str(&unescape(rest));
            break;
        }
    }
    out.trim().to_owned()
}

/// The failing tests and the counts in a JUnit XML document. Tolerant: unknown elements and
/// attributes are skipped, nothing is validated.
pub fn parse_junit(xml: &str) -> (Vec<Failure>, Counts) {
    let mut fails = Vec::new();
    let mut c = Counts::default();
    let mut seconds = 0.0;
    let mut timed = false;
    // nested suites: only the outermost ones' time counts
    let mut depth = 0usize;
    let mut i = 0;
    while let Some(off) = xml[i..].find('<') {
        let start = i + off;
        let Some(end_rel) = xml[start..].find('>') else { break };
        let end = start + end_rel;
        let tag = &xml[start + 1..end];
        i = end + 1;
        if tag.starts_with("testsuite") && !tag.starts_with("testsuites") {
            if depth == 0
                && let Some(t) = attr(&attrs(tag), "time").and_then(|t| t.parse::<f64>().ok())
            {
                seconds += t;
                timed = true;
            }
            if !tag.ends_with('/') {
                depth += 1;
            }
        } else if tag.starts_with("/testsuite") && !tag.starts_with("/testsuites") {
            depth = depth.saturating_sub(1);
        } else if tag.starts_with("testcase") && tag[8..].starts_with(|ch: char| ch.is_whitespace() || ch == '/') {
            let a = attrs(tag);
            let name = attr(&a, "name").unwrap_or("test");
            let class = attr(&a, "classname").filter(|s| !s.is_empty());
            let full = class.map_or_else(|| name.to_owned(), |k| format!("{k} › {name}"));
            let file = attr(&a, "file").map(str::to_owned);
            let line = attr(&a, "line").and_then(|l| l.parse().ok());
            let body = if tag.ends_with('/') {
                ""
            } else {
                let close = xml[i..].find("</testcase>").map_or(xml.len(), |e| i + e);
                let b = &xml[i..close];
                i = (close + 11).min(xml.len());
                b
            };
            let outcome = ["failure", "error"].iter().find_map(|k| body.find(&format!("<{k}")).map(|p| (*k, p)));
            if let Some((kind, p)) = outcome {
                let tag_end = body[p..].find('>').map_or(body.len(), |e| p + e);
                let fa = attrs(&body[p + 1..tag_end]);
                let text = if body[..tag_end].ends_with('/') {
                    String::new()
                } else {
                    let close = body[tag_end..].find(&format!("</{kind}>")).map_or(body.len(), |e| tag_end + e);
                    inner_text(&body[(tag_end + 1).min(close)..close])
                };
                if kind == "failure" {
                    c.failed += 1;
                } else {
                    c.errors += 1;
                }
                let message = attr(&fa, "message").map(str::to_owned).unwrap_or_default();
                let message = if message.is_empty() { text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_owned() } else { message };
                fails.push(Failure {
                    name: full,
                    file,
                    line,
                    class: attr(&fa, "type").filter(|t| !t.is_empty()).map(str::to_owned),
                    message: message.lines().next().unwrap_or("").to_owned(),
                    text,
                });
            } else if body.contains("<skipped") {
                c.skipped += 1;
            } else {
                c.passed += 1;
            }
        }
    }
    if timed {
        c.seconds = Some(seconds);
    }
    (fails, c)
}

pub fn junit_events(xml: &str, base: &Base, root: Option<&Path>) -> (Vec<Value>, Counts) {
    let (fails, counts) = parse_junit(xml);
    (fails.iter().map(|f| failure_event(f, "junit", base, root)).collect(), counts)
}

/// `glint junit <file>…`
pub fn junit(files: &[PathBuf], base: &Base, client: &Client) -> Result<(), String> {
    let root = std::env::current_dir().ok();
    let mut events = Vec::new();
    let mut total = Counts::default();
    for f in files {
        let xml = std::fs::read_to_string(f).map_err(|e| format!("cannot read {}: {e}", f.display()))?;
        let (evs, c) = junit_events(&xml, base, root.as_deref());
        events.extend(evs);
        add(&mut total, &c);
    }
    if !total.any() {
        return Err("no test cases in those files".into());
    }
    events.push(summary_event("junit", &total, base));
    client.post(&events).map_err(|e| format!("cannot send to {}: {e}", client.base()))?;
    eprintln!("glint: {} failing of {} tests sent", total.failed + total.errors, total.failed + total.errors + total.passed + total.skipped);
    Ok(())
}

fn add(t: &mut Counts, c: &Counts) {
    t.failed += c.failed;
    t.errors += c.errors;
    t.passed += c.passed;
    t.skipped += c.skipped;
    if let Some(s) = c.seconds {
        t.seconds = Some(t.seconds.unwrap_or(0.0) + s);
    }
}

/// JUnit XML files under `root` written since `since` (build and dependency folders skipped).
pub fn junit_files(root: &Path, since: SystemTime) -> Vec<PathBuf> {
    const SKIP: &[&str] = &["node_modules", "vendor", "target", "venv", "__pycache__", "dist"];
    let mut out = Vec::new();
    let mut todo = vec![(root.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((dir, depth)) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 20_000 {
                return out;
            }
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if depth < 6 && !SKIP.contains(&name.as_str()) && !name.starts_with('.') {
                    todo.push((p, depth + 1));
                }
            } else if ft.is_file()
                && name.ends_with(".xml")
                && e.metadata().ok().and_then(|m| m.modified().ok()).is_some_and(|m| m >= since)
                && let Ok(mut f) = std::fs::File::open(&p)
            {
                let mut head = [0u8; 2048];
                let n = f.read(&mut head).unwrap_or(0);
                if String::from_utf8_lossy(&head[..n]).contains("<testsuite") {
                    out.push(p);
                }
            }
        }
    }
    out.sort();
    out
}

// ---------------------------------------------------------------- command output

static FAIL_LINES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    [
        // pytest's short summary: FAILED tests/test_cart.py::test_total - AssertionError: …
        ("pytest", r"^(?:FAILED|ERROR) ([^\s:]+::\S+)(?: - (.*))?$"),
        // jest: ● Cart › adds up
        ("jest", r"^\s*● (.+? › .+)$"),
        // vitest: FAIL  src/cart.test.ts > Cart > adds up
        ("vitest", r"^\s*(?:FAIL|×|✗)\s+(\S+\.\w+ > .+?)(?:\s+\d+ms)?$"),
        // go test: --- FAIL: TestTotal (0.00s)
        ("go", r"^\s*--- FAIL: (\S+)"),
        // cargo test: test cart::adds_up ... FAILED
        ("cargo", r"^test (\S+) \.\.\. FAILED$"),
        // node --test (spec reporter): ✖ adds up (1.2ms)
        ("node:test", r"^\s*✖ (.+?) \(\d+(?:\.\d+)?m?s\)$"),
        // PHPUnit: 1) Tests\CartTest::testTotal
        ("phpunit", r"^\d+\) ([\w\\]+::\w+)"),
        // rspec: rspec ./spec/cart_spec.rb:12 # Cart adds up
        ("rspec", r"^rspec (\S+?):(\d+) # (.+)$"),
        // Playwright (list, line and dot reporters): [chromium] › tests/cart.spec.ts:6:3 › cart › total ───
        ("playwright", r"^\s*(?:\d+\) )?\[[^\]]+\] › (\S+?):(\d+):\d+ › (.+?)(?: ─+)?$"),
    ]
    .into_iter()
    .map(|(r, p)| (r, Regex::new(p).expect("regex")))
    .collect()
});

static SUMMARY: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    [
        ("pytest", r"^(?:=+ )?(\d+ (?:passed|failed|errors?|skipped|deselected|xfailed|xpassed)(?:, \d+ \w+)*) in ([\d.]+)s\b"),
        ("jest", r"^Tests:\s+(.+ total)$"),
        ("vitest", r"^\s*Tests\s+(.+)\(\d+\)$"),
        ("cargo", r"^test result: \w+\. (.+?); finished in ([\d.]+)s"),
        ("phpunit", r"^(?:OK \((\d+) tests?|Tests: (\d+), Assertions: \d+(.*))"),
        ("node:test", r"^ℹ (tests|pass|fail|skipped|todo|duration_ms) ([\d.]+)$"),
        ("mocha", r"^\s+(\d+) (passing|failing|pending)"),
        // Playwright: one line per count, "  1 passed (1.4s)" on the last one
        ("playwright", r"^\s{2}(\d+ (?:passed|failed|flaky|skipped|interrupted))(?: \(([\d.]+)s\))?$"),
        // Cypress: "✖  1 of 4 failed (25%)" or "✔  All 4 passed (100%)"
        ("cypress", r"^\s*[✖✔]\s+(?:(\d+) of (\d+) failed|All (\d+) passed)\b"),
    ]
    .into_iter()
    .map(|(r, p)| (r, Regex::new(p).expect("regex")))
    .collect()
});

static NUM_WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+) (failed|failures?|errors?|passed|skipped|ignored|todo|pending|deselected|xfailed|xpassed|incomplete|risky)").expect("regex"));
static PHPUNIT_PART: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(Failures|Errors|Skipped|Incomplete): (\d+)").expect("regex"));

/// What a test command's output says: the failing tests and the counts.
#[derive(Debug, Default)]
pub struct OutputScan {
    pub runner: Option<&'static str>,
    pub fails: Vec<Failure>,
    names: BTreeSet<String>,
    pub counts: Counts,
}

impl OutputScan {
    pub fn line(&mut self, raw: &str) {
        let clean = strip_ansi(raw);
        let line = clean.trim_end();
        for (runner, re) in FAIL_LINES.iter() {
            if let Some(c) = re.captures(line) {
                let (name, file, lineno, message) = match *runner {
                    "pytest" => (c[1].to_owned(), c[1].split("::").next().map(str::to_owned), None, c.get(2).map_or("", |m| m.as_str()).to_owned()),
                    "rspec" => (c[3].to_owned(), Some(c[1].to_owned()), c[2].parse().ok(), String::new()),
                    "vitest" => (c[1].to_owned(), c[1].split(" > ").next().map(str::to_owned), None, String::new()),
                    "playwright" => (c[3].to_owned(), Some(c[1].to_owned()), c[2].parse().ok(), String::new()),
                    _ => (c[1].trim().to_owned(), None, None, String::new()),
                };
                if self.names.insert(name.clone()) {
                    self.runner.get_or_insert(runner);
                    self.fails.push(Failure { name, file, line: lineno, class: None, message, text: String::new() });
                }
                return;
            }
        }
        for (runner, re) in SUMMARY.iter() {
            if let Some(c) = re.captures(line) {
                self.runner.get_or_insert(runner);
                self.summary(runner, &c);
                return;
            }
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // counts printed by the runner
    fn summary(&mut self, runner: &str, c: &regex::Captures<'_>) {
        match runner {
            "node:test" => {
                let n: f64 = c[2].parse().unwrap_or(0.0);
                match &c[1] {
                    "pass" => self.counts.passed = n as u64,
                    "fail" => self.counts.failed = n as u64,
                    "skipped" | "todo" => self.counts.skipped += n as u64,
                    "duration_ms" => self.counts.seconds = Some(n / 1000.0),
                    _ => {}
                }
            }
            "playwright" => {
                let (n, word) = c[1].split_once(' ').unwrap_or(("0", ""));
                let n: u64 = n.parse().unwrap_or(0);
                if let Some(s) = c.get(2) {
                    self.counts.seconds = s.as_str().parse().ok();
                }
                match word {
                    "passed" => self.counts.passed = n,
                    "failed" => self.counts.failed = n,
                    "flaky" => self.counts.flaky = n,
                    "skipped" => self.counts.skipped = n,
                    _ => self.counts.errors = n,
                }
            }
            "cypress" => {
                if let Some(f) = c.get(1) {
                    let failed: u64 = f.as_str().parse().unwrap_or(0);
                    let total: u64 = c[2].parse().unwrap_or(0);
                    self.counts.failed = failed;
                    self.counts.passed = total.saturating_sub(failed);
                } else if let Some(p) = c.get(3) {
                    self.counts.passed = p.as_str().parse().unwrap_or(0);
                }
            }
            "mocha" => {
                let n = c[1].parse().unwrap_or(0);
                match &c[2] {
                    "passing" => self.counts.passed = n,
                    "failing" => self.counts.failed = n,
                    _ => self.counts.skipped = n,
                }
            }
            "phpunit" => {
                if let Some(n) = c.get(1) {
                    self.counts.passed = n.as_str().parse().unwrap_or(0);
                } else {
                    let total: u64 = c[2].parse().unwrap_or(0);
                    let rest = c.get(3).map_or("", |m| m.as_str());
                    let mut k = Counts::default();
                    for p in PHPUNIT_PART.captures_iter(rest) {
                        let n: u64 = p[2].parse().unwrap_or(0);
                        match &p[1] {
                            "Failures" => k.failed = n,
                            "Errors" => k.errors = n,
                            _ => k.skipped += n,
                        }
                    }
                    k.passed = total.saturating_sub(k.failed + k.errors + k.skipped);
                    self.counts = k;
                }
            }
            _ => {
                let mut k = Counts { seconds: c.get(2).and_then(|s| s.as_str().parse().ok()), ..Counts::default() };
                for w in NUM_WORD.captures_iter(&c[1]) {
                    let n: u64 = w[1].parse().unwrap_or(0);
                    match &w[2] {
                        "failed" | "failure" | "failures" => k.failed += n,
                        "error" | "errors" => k.errors += n,
                        "passed" => k.passed += n,
                        _ => k.skipped += n,
                    }
                }
                if runner == "cargo" {
                    // one summary line per test binary
                    add(&mut self.counts, &k);
                } else {
                    self.counts = k;
                }
            }
        }
    }
}

// ---------------------------------------------------------------- after `glint run`

/// What the SDKs already sent into `run`: (failing tests, a summary).
fn reported(url: &str, run: &str) -> (usize, bool) {
    let agent = crate::client::builder().timeout(std::time::Duration::from_secs(3)).build();
    let got: Option<Value> = agent.get(&format!("{}/v1/events?run={run}&limit=5000", url.trim_end_matches('/'))).call().ok().and_then(|r| r.into_json().ok());
    let events = got.as_ref().and_then(|v| v["events"].as_array()).cloned().unwrap_or_default();
    let tests = events.iter().filter(|e| e["kind"] == "core.exception" && e["payload"]["test"].is_object()).count();
    let summary = events.iter().any(|e| e["kind"] == "core.measure" && e["payload"]["test"].is_object());
    (tests, summary)
}

/// What `glint run` sends when the command is done: nothing when Glint's runner hooks reported into
/// the run (`GLINT_RUN`), else the JUnit XML files it wrote, else what its output said.
/// Returns whether the command ran tests (Glint's runner hooks saw them, a JUnit file, or its
/// output said so).
pub fn report(url: &str, base: &Base, client: &Client, scan: &OutputScan, started: SystemTime, secs: f64) -> bool {
    let (tests, summary) = reported(url, &base.run);
    if summary || tests > 0 {
        return true; // Glint's runner hooks saw it, stacks included
    }
    let root = std::env::current_dir().ok();
    let mut events = Vec::new();
    let files = root.as_deref().map(|r| junit_files(r, started)).unwrap_or_default();
    let (runner, counts) = if files.is_empty() {
        let runner = scan.runner.unwrap_or("tests");
        events.extend(scan.fails.iter().map(|f| failure_event(f, runner, base, root.as_deref())));
        let mut c = scan.counts;
        c.failed = c.failed.max(scan.fails.len() as u64);
        (runner, c)
    } else {
        let mut total = Counts::default();
        for f in &files {
            if let Ok(xml) = std::fs::read_to_string(f) {
                let (evs, c) = junit_events(&xml, base, root.as_deref());
                events.extend(evs);
                add(&mut total, &c);
            }
        }
        (scan.runner.unwrap_or("junit"), total)
    };
    if !counts.any() && events.is_empty() {
        return scan.runner.is_some(); // not a test command, or one Glint cannot read
    }
    let counts = Counts { seconds: Some(counts.seconds.unwrap_or(secs)), ..counts };
    events.push(summary_event(runner, &counts, base));
    if let Err(e) = client.post(&events) {
        eprintln!("glint: test results not sent ({e})");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Base {
        Base { run: "run-1".into(), project: None, label: None, color: None, tags: vec![], origin: json!({}) }
    }

    const JUNIT: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<testsuites><testsuite name="pytest" errors="0" failures="1" skipped="1" tests="4" time="0.42">
<testcase classname="tests.test_cart" name="test_total" file="tests/test_cart.py" line="11" time="0.01"><failure message="assert 41 == 42">def test_total():
&gt;       assert total([20, 21]) == 42
E       assert 41 == 42

tests/test_cart.py:13: AssertionError</failure></testcase>
<testcase classname="tests.test_cart" name="test_ok" time="0.01"/>
<testcase classname="tests.test_cart" name="test_skip" time="0"><skipped message="later"/></testcase>
<testcase classname="Cart" name="adds &amp; rounds" time="0.002"><error type="TypeError"><![CDATA[TypeError: x is undefined
    at Object.<anonymous> (/app/src/cart.test.js:7:5)]]></error></testcase>
</testsuite></testsuites>"#;

    #[test]
    fn junit_failures_and_counts() {
        let (f, c) = parse_junit(JUNIT);
        assert_eq!(c, Counts { failed: 1, errors: 1, passed: 1, skipped: 1, seconds: Some(0.42), ..Counts::default() });
        assert_eq!(f[0].name, "tests.test_cart › test_total");
        assert_eq!(f[0].message, "assert 41 == 42");
        assert_eq!(f[0].file.as_deref(), Some("tests/test_cart.py"));
        assert_eq!(f[1].name, "Cart › adds & rounds");
        assert_eq!(f[1].class.as_deref(), Some("TypeError"));
        assert!(f[1].text.contains("cart.test.js:7:5"));
        let e = failure_event(&f[1], "junit", &base(), Some(Path::new("/app")));
        assert_eq!(e["meta"]["label"], LABEL);
        assert_eq!(e["payload"]["frames"][0]["file"], "/app/src/cart.test.js");
        assert_eq!(e["origin"]["file"], "/app/src/cart.test.js");
        let e = failure_event(&f[0], "junit", &base(), Some(Path::new("/app")));
        assert_eq!(e["payload"]["test"]["file"], "/app/tests/test_cart.py");
        assert_eq!(e["payload"]["class"], "AssertionError");
        assert_eq!(e["payload"]["test"]["line"], 11);
    }

    #[test]
    fn summary_names_the_run() {
        let s = summary_event("pytest", &Counts { failed: 2, passed: 41, seconds: Some(3.24), ..Counts::default() }, &base());
        assert_eq!(s["payload"]["name"], "pytest: 2 failed, 41 passed in 3.2 s");
        assert_eq!(s["payload"]["test"]["passed"], 41);
        assert!(s["meta"].get("level").is_none());
    }

    fn scan(text: &str) -> OutputScan {
        let mut s = OutputScan::default();
        for l in text.lines() {
            s.line(l);
        }
        s
    }

    #[test]
    fn output_of_common_runners() {
        let s = scan("FAILED tests/test_cart.py::test_total - AssertionError: assert 41 == 42\n====== 1 failed, 3 passed, 1 skipped in 0.21s ======");
        let q = scan("3 failed, 2 passed, 1 skipped in 0.17s");
        assert_eq!((q.counts.failed, q.counts.passed, q.counts.skipped), (3, 2, 1));
        let e = failure_event(&s.fails[0], "pytest", &base(), None);
        assert_eq!((e["payload"]["class"].as_str(), e["payload"]["message"].as_str()), (Some("AssertionError"), Some("assert 41 == 42")));
        assert_eq!(s.runner, Some("pytest"));
        assert_eq!(s.fails[0].file.as_deref(), Some("tests/test_cart.py"));
        assert_eq!(s.fails[0].message, "AssertionError: assert 41 == 42");
        assert_eq!(s.counts, Counts { failed: 1, passed: 3, skipped: 1, seconds: Some(0.21), ..Counts::default() });

        let s = scan("FAIL src/cart.test.js\n  ● Cart › adds up\n\n    expect(received).toBe(expected)\nTests:       1 failed, 2 passed, 3 total");
        assert_eq!(s.fails[0].name, "Cart › adds up");
        assert_eq!((s.counts.failed, s.counts.passed), (1, 2));

        let s = scan("--- FAIL: TestTotal (0.00s)\nFAIL\nok  \tshop/x\t0.01s");
        assert_eq!(s.fails[0].name, "TestTotal");

        let s = scan("test cart::adds_up ... FAILED\ntest result: FAILED. 4 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s");
        assert_eq!(s.fails[0].name, "cart::adds_up");
        assert_eq!((s.counts.failed, s.counts.passed), (1, 4));

        let s = scan("There was 1 failure:\n\n1) Tests\\CartTest::testTotal\nFailed asserting that 41 matches expected 42.\n\nTests: 3, Assertions: 3, Failures: 1.");
        assert_eq!(s.fails[0].name, "Tests\\CartTest::testTotal");
        assert_eq!((s.counts.failed, s.counts.passed), (1, 2));

        let s = scan("✖ adds up (1.2ms)\nℹ tests 2\nℹ pass 1\nℹ fail 1\nℹ duration_ms 52.1");
        assert_eq!(s.fails[0].name, "adds up");
        assert_eq!(s.counts.failed, 1);

        let s = scan("  2 passing (8ms)\n  1 failing\n");
        assert_eq!((s.counts.failed, s.counts.passed), (1, 2));

        let s = scan("    [plain] › tests/cart.spec.js:6:3 › cart › total is wrong ───────\n  1 failed\n  1 flaky\n  2 passed (1.4s)");
        assert_eq!(s.runner, Some("playwright"));
        assert_eq!(s.fails[0].name, "cart › total is wrong");
        assert_eq!(s.fails[0].file.as_deref(), Some("tests/cart.spec.js"));
        assert_eq!(s.fails[0].line, Some(6));
        assert_eq!(s.counts, Counts { failed: 1, flaky: 1, passed: 2, seconds: Some(1.4), ..Counts::default() });

        let s = scan("  ✖  1 of 4 failed (25%)");
        assert_eq!(s.runner, Some("cypress"));
        assert_eq!((s.counts.failed, s.counts.passed), (1, 3));

        let s = scan("  ✔  All 3 passed (100%)");
        assert_eq!((s.counts.failed, s.counts.passed), (0, 3));

        let s = scan("compiling…\nall good");
        assert!(s.runner.is_none() && s.fails.is_empty());
    }
}
