//! `glint tail <file>`: follow a log file an app writes itself and send its errors to Glint.
//!
//! An app that catches its errors and writes them to its own file never crashes, so nothing
//! reaches Glint. This reads the file as it grows (from its end, unless `--from-start`), keeps
//! stack traces with the line they belong to, and sends each record of level error or worse, or
//! that holds an exception, as an event marked `handled`. A record with a stack becomes a
//! `core.exception` with its frames, so it groups with the same failure from elsewhere; other
//! records a `core.log`. The file may be truncated or replaced (log rotation): reading starts over.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glint_protocol::Level;
use serde_json::{Value, json};

use crate::client::Client;
use crate::lines::{Base, Line, Patterns, classify, is_continuation, log_envelope, sniff_level};
use crate::stack;

const POLL: Duration = Duration::from_millis(300);
/// A record that sees no continuation line for this long is complete.
const IDLE: Duration = Duration::from_millis(250);
const MAX_RECORD: usize = 64 * 1024;

/// Joins a record's stack onto it: indented and `at` lines, and the `Class: message` line that
/// ends a Python traceback or follows a logged error line (`logger.exception()` writes the message,
/// then the traceback; some apps write the message, then `err.stack`).
#[derive(Default)]
struct Folder {
    current: Option<(String, Instant)>,
}

impl Folder {
    fn joins(cur: &str, line: &str) -> bool {
        if is_continuation(line) {
            return true;
        }
        if !stack::is_head(line) {
            return false;
        }
        let first = cur.lines().next().unwrap_or("");
        first.trim_start().starts_with("Traceback (most recent call last)")
            || (sniff_level(first).is_some_and(|l| l >= Level::Error) && !cur.lines().any(stack::is_head))
    }

    fn push(&mut self, line: String, now: Instant) -> Option<String> {
        if let Some((cur, at)) = &mut self.current
            && cur.len() + line.len() < MAX_RECORD
            && Self::joins(cur, &line)
        {
            cur.push('\n');
            cur.push_str(&line);
            *at = now;
            return None;
        }
        self.current.replace((line, now)).map(|(s, _)| s)
    }

    fn tick(&mut self, now: Instant) -> Option<String> {
        match &self.current {
            Some((_, at)) if now.duration_since(*at) >= IDLE => self.current.take().map(|(s, _)| s),
            _ => None,
        }
    }

    fn finish(&mut self) -> Option<String> {
        self.current.take().map(|(s, _)| s)
    }
}

pub struct Args {
    pub file: PathBuf,
    pub from_start: bool,
    /// Stop after reading what is there (tests, one-off imports).
    pub once: bool,
    pub patterns: Patterns,
}

/// The event for one record of the log, or `None` when it is not an error.
pub fn record_event(record: &str, base: &Base, patterns: &Patterns) -> Option<Value> {
    let line = patterns.apply(classify(record), record);
    let parsed = stack::parse(record);
    let level = match &line {
        Line::Log { level, .. } => *level,
        Line::Envelope(_) => return None,
    };
    if level.is_none_or(|l| l < Level::Error) && parsed.as_ref().is_none_or(|p| p.frames.is_empty()) {
        return None;
    }
    let mut env = match &parsed {
        Some(p) if !p.frames.is_empty() || level.is_some_and(|l| l >= Level::Error) => {
            let mut env = base.envelope("core.exception", p.payload());
            let first = record.lines().next().unwrap_or("").trim();
            if !first.is_empty() && !first.contains(&p.message) {
                env["payload"]["context"] = json!({ "log": first.chars().take(500).collect::<String>() });
            }
            if let Some(site) = p.site() {
                env["origin"]["file"] = site["file"].clone();
                env["origin"]["line"] = site["line"].clone();
            }
            env["meta"]["level"] = json!(level.filter(|l| *l >= Level::Error).unwrap_or(Level::Error).as_str());
            env
        }
        _ => log_envelope(line, base),
    };
    env["meta"]["handled"] = json!(true);
    Some(env)
}

pub fn run(args: &Args, base: &Base, client: &Client) -> Result<(), String> {
    let path = args.file.as_path();
    // A file the app creates later (an Electron app's userData log on its first start): wait for
    // it, then read it whole.
    let exists = path.is_file();
    if !exists && args.once {
        return Err(format!("cannot read {}: no such file", path.display()));
    }
    let mut pos = if args.from_start || !exists { 0 } else { std::fs::metadata(path).map(|m| m.len()).map_err(|e| format!("cannot read {}: {e}", path.display()))? };
    if !args.once {
        let wait = if exists { "" } else { " once it exists" };
        eprintln!("glint: following {}{wait} (errors and their stacks go to Glint; Ctrl-C to stop)", path.display());
    }
    let mut id = file_id(path);
    let mut rest = Vec::new();
    let mut folder = Folder::default();
    let mut batch = Vec::new();
    let mut down = false;
    loop {
        // Truncated, or replaced by a new file (rotation): read the new one from its start.
        let now_id = file_id(path);
        let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if now_id != id || len < pos {
            id = now_id;
            pos = 0;
            rest.clear();
        }
        if len > pos
            && let Ok(mut f) = File::open(path)
            && f.seek(SeekFrom::Start(pos)).is_ok()
        {
            let mut buf = Vec::new();
            if let Ok(n) = f.take(8 * 1024 * 1024).read_to_end(&mut buf) {
                pos += n as u64;
                rest.extend_from_slice(&buf);
            }
        }
        while let Some(i) = rest.iter().position(|b| *b == b'\n') {
            let raw: Vec<u8> = rest.drain(..=i).collect();
            let line = String::from_utf8_lossy(&raw);
            let line = line.trim_end_matches(['\n', '\r']).to_owned();
            if let Some(rec) = folder.push(line, Instant::now()) {
                batch.extend(record_event(&rec, base, &args.patterns));
            }
        }
        let done = args.once && pos >= len;
        let pending = if done { folder.finish() } else { folder.tick(Instant::now()) };
        if let Some(rec) = pending {
            batch.extend(record_event(&rec, base, &args.patterns));
        }
        if !batch.is_empty() {
            match client.post(&batch) {
                Ok(_) => {
                    if down {
                        eprintln!("glint: reconnected to {}", client.base());
                        down = false;
                    }
                }
                Err(e) => {
                    if !down {
                        eprintln!("glint: cannot send to {} ({e}); errors are dropped until it is back", client.base());
                        down = true;
                    }
                }
            }
            batch.clear();
        }
        if done {
            return Ok(());
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(unix)]
fn file_id(p: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).ok().map(|m| m.ino())
}

#[cfg(not(unix))]
fn file_id(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok().and_then(|m| m.created().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Base {
        Base { run: "tail-1".into(), project: None, label: Some("app.log".into()), color: None, tags: vec![], origin: json!({}) }
    }

    #[test]
    fn errors_with_stacks_become_exceptions() {
        let e = record_event("2026-11-28 10:00:01 [error] Save failed\nTypeError: x is undefined\n    at save (/app/src/store.js:12:7)", &base(), &Patterns::default()).unwrap();
        assert_eq!(e["kind"], "core.exception");
        assert_eq!(e["payload"]["class"], "TypeError");
        assert_eq!(e["origin"]["file"], "/app/src/store.js");
        assert_eq!(e["meta"]["handled"], true);
        assert_eq!(e["meta"]["level"], "error");
        assert_eq!(e["payload"]["context"]["log"], "2026-11-28 10:00:01 [error] Save failed");
    }

    #[test]
    fn plain_error_lines_are_logs_and_the_rest_is_left_out() {
        let e = record_event("[2026-11-28 10:00:01] ERROR Payment failed: card declined", &base(), &Patterns::default()).unwrap();
        assert_eq!(e["kind"], "core.log");
        assert_eq!(e["meta"]["level"], "error");
        assert_eq!(e["meta"]["handled"], true);
        assert!(record_event("[2026-11-28 10:00:01] INFO started on :3000", &base(), &Patterns::default()).is_none());
        assert!(record_event("warning: disk at 80%", &base(), &Patterns::default()).is_none());
        let j = record_event(r#"{"level":50,"msg":"db down","time":1}"#, &base(), &Patterns::default()).unwrap();
        assert_eq!(j["payload"]["message"], "db down");
    }

    #[test]
    fn stacks_stay_with_their_line() {
        let t0 = Instant::now();
        let mut f = Folder::default();
        let mut out = Vec::new();
        for l in ["INFO up", "ERROR Save failed", "TypeError: x is undefined", "    at save (/app/s.js:1:1)", "Traceback (most recent call last):", "  File \"/a.py\", line 2, in f", "ValueError: bad", "INFO next", "KeyError: lonely"] {
            out.extend(f.push(l.to_owned(), t0));
        }
        out.extend(f.finish());
        assert_eq!(out.len(), 5, "{out:?}");
        assert!(out[1].starts_with("ERROR Save failed\nTypeError"));
        assert!(out[2].ends_with("ValueError: bad"));
        assert_eq!(out[4], "KeyError: lonely");
    }

    #[test]
    fn follows_a_growing_file_once() {
        let dir = std::env::temp_dir().join(format!("glint-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("app.log");
        std::fs::write(&f, "INFO ok\nERROR boom\nTraceback (most recent call last):\n  File \"/a.py\", line 2, in f\nValueError: bad\n").unwrap();
        // No glintd on this port: sending fails quietly, reading still completes.
        let r = run(&Args { file: f, from_start: true, once: true, patterns: Patterns::default() }, &base(), &Client::new("http://127.0.0.1:9"));
        assert!(r.is_ok());
        std::fs::remove_dir_all(dir).ok();
    }
}
