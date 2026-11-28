//! `glint run`: run a program for a while the way a coding agent needs it, and say what failed.
//!
//! ```text
//! glint run --timeout 20 -- npx electron .      # an Electron app, hidden, for 20 s
//! glint run -- npm test                          # any program: its failures, summed up
//! ```
//!
//! The program runs in a process group of its own with Glint's Node shim loaded (when `glint
//! install` wrote it and NODE_OPTIONS lacks it). For Electron apps in development the shim then
//! keeps every window hidden and unfocused and gives the app a temporary userData folder
//! (`GLINT_ELECTRON_HIDDEN`, `GLINT_ELECTRON_USER_DATA`, see sdks/js/src/electron.js); `--show`
//! leaves windows alone. At the time limit, on Ctrl-C, or when the program exits, whatever it
//! started is stopped: SIGTERM, then SIGKILL after a grace period, sent only to the program's
//! own process group and the processes it started (found by parent pid), never anything else.
//!
//! Then one short summary on stderr: the failures Glint recorded from those processes while it
//! ran, grouped like Problems. Exit status: the program's own when it failed, else 1 when Glint
//! recorded a failure, else 0 (also when the time limit stopped it). 130 after Ctrl-C.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, ExitStatus};
use std::time::{Duration, Instant};

use glint_protocol::Envelope;
use serde_json::Value;

pub struct Args {
    pub command: Vec<String>,
    /// Seconds; 0 for no limit.
    pub timeout: u64,
    pub show: bool,
    pub project: Option<String>,
}

/// How the program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Exited(i32),
    /// Stopped at the time limit.
    Limit,
    /// Ctrl-C or SIGTERM to `glint run`.
    Interrupted,
}

pub fn run(base: &str, a: &Args) -> ExitCode {
    let base = base.trim_end_matches('/');
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("glint run: {e}");
            return ExitCode::from(2);
        }
    };
    let http = crate::client::builder().timeout_connect(Duration::from_secs(1)).timeout(Duration::from_secs(10)).build();
    // Where the stream is now: only what happens from here on counts.
    let cursor = match http.get(&format!("{base}/v1/events?limit=1")).call() {
        Ok(r) => Some(r.into_json::<Value>().ok().and_then(|v| v["events"][0]["id"].as_str().map(str::to_owned))),
        Err(_) => None,
    };
    if cursor.is_none() {
        eprintln!("glint run: glintd is not reachable at {base}; running without a summary");
    }
    let temp = std::env::temp_dir().join(format!("glint-run-{}", ulid::Ulid::new().to_string().to_lowercase()));
    let user_data = temp.join("user-data");
    let _ = std::fs::create_dir_all(&user_data);

    let started = Instant::now();
    let since = chrono::Utc::now();
    let (end, pids) = rt.block_on(supervise(base, a, &user_data));
    let _ = std::fs::remove_dir_all(&temp);
    let took = started.elapsed().as_secs_f64();

    let end = match end {
        Ok(end) => end,
        Err(e) => {
            eprintln!("glint run: cannot run `{}`: {e}", a.command[0]);
            return ExitCode::from(127);
        }
    };
    eprintln!("glint run: {}", ending(end, took, a.timeout));

    let mut failed = 0;
    if let Some(cursor) = cursor {
        // Events of the last moments are still on their way (a renderer's go through the main
        // process): give them a moment.
        std::thread::sleep(Duration::from_millis(700));
        let mut url = format!("{base}/v1/events?failures=1&limit=1000");
        if let Some(c) = &cursor {
            url.push_str(&format!("&after={c}"));
        }
        match http.get(&url).call().ok().and_then(|r| r.into_json::<Value>().ok()) {
            Some(v) => {
                let events: Vec<Envelope> = v["events"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|e| serde_json::from_value(e.clone()).ok()).collect())
                    .unwrap_or_default();
                let events: Vec<Envelope> = events.into_iter().filter(|e| e.ts >= since - chrono::Duration::seconds(1)).collect();
                let lines = summarize(&events, &pids);
                failed = lines.iter().map(|l| l.count).sum::<usize>();
                print_summary(&lines, base);
            }
            None => eprintln!("glint run: could not read what Glint recorded from {base}"),
        }
    }
    let code = match end {
        End::Interrupted => 130,
        End::Exited(c) if c != 0 => c,
        _ if failed > 0 => 1,
        _ => 0,
    };
    ExitCode::from(u8::try_from(code.clamp(0, 255)).unwrap_or(1))
}

fn ending(end: End, took: f64, limit: u64) -> String {
    match end {
        End::Exited(0) => format!("exited after {took:.1} s"),
        End::Exited(c) => format!("exited with status {c} after {took:.1} s"),
        End::Limit => format!("stopped at the time limit ({limit} s)"),
        End::Interrupted => format!("interrupted after {took:.1} s"),
    }
}

/// Runs the program and watches it; returns how it ended and every pid it had.
async fn supervise(base: &str, a: &Args, user_data: &Path) -> (std::io::Result<End>, HashSet<u32>) {
    let mut cmd = tokio::process::Command::new(&a.command[0]);
    cmd.args(&a.command[1..]).env("GLINT_URL", base);
    if let Some(p) = &a.project {
        cmd.env("GLINT_PROJECT", p);
    }
    if !a.show {
        cmd.env("GLINT_ELECTRON_HIDDEN", "1").env("GLINT_ELECTRON_USER_DATA", user_data);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let shim = home.map(|h| h.join(".glint/sdk/js/global.mjs")).filter(|p| p.is_file());
    if let Some(v) = node_options(std::env::var("NODE_OPTIONS").ok().as_deref(), shim.as_deref()) {
        cmd.env("NODE_OPTIONS", v);
    }
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (Err(e), HashSet::new()),
    };
    let root = child.id().unwrap_or(0);
    let mut pids: HashSet<u32> = HashSet::from([root]);
    let limit = async {
        if a.timeout == 0 {
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(Duration::from_secs(a.timeout)).await;
    };
    tokio::pin!(limit);
    let mut tick = tokio::time::interval(Duration::from_millis(150));
    let end = loop {
        tokio::select! {
            st = child.wait() => break st.map(|s| End::Exited(status_code(s))),
            () = &mut limit => break Ok(End::Limit),
            () = interrupted() => break Ok(End::Interrupted),
            _ = tick.tick() => pids.extend(descendants(&ps_table(), root)),
        }
    };
    pids.extend(descendants(&ps_table(), root));
    // Stop what is left: the whole program at the limit or on Ctrl-C, helpers that outlived it
    // otherwise (an Electron GPU process, a dev server the program started).
    stop(&mut child, root, &mut pids).await;
    (end, pids)
}

async fn interrupted() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut int), Ok(mut term)) = (signal(SignalKind::interrupt()), signal(SignalKind::terminate())) else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = int.recv() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

fn status_code(s: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = s.signal() {
            return 128 + sig;
        }
    }
    s.code().unwrap_or(1)
}

/// Stops what is left of the program: SIGTERM to the program itself first, so it can end its own
/// helpers (Electron quits its renderers; npx and electron-forge pass the signal on), then SIGTERM
/// to its whole process group and the processes below it, then SIGKILL.
async fn stop(child: &mut tokio::process::Child, root: u32, pids: &mut HashSet<u32>) {
    #[cfg(unix)]
    {
        // Only the program's group and processes still below it: a pid seen earlier may belong
        // to someone else by now.
        let group_alive = || std::process::Command::new("kill").args(["-0", "--", &format!("-{root}")]).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
        let wait_gone = async |child: &mut tokio::process::Child, pids: &mut HashSet<u32>, secs: u64| -> Vec<u32> {
            let deadline = Instant::now() + Duration::from_secs(secs);
            loop {
                let _ = child.try_wait(); // reap the program, or it stays a zombie in ps
                let live = descendants(&ps_table(), root);
                pids.extend(live.iter().copied());
                if (live.is_empty() && !group_alive()) || Instant::now() >= deadline {
                    return live;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        // A program that ended by itself gets a moment for its helpers to follow it; one still
        // running gets time to quit cleanly.
        let running = matches!(child.try_wait(), Ok(None));
        if running {
            signal_all("TERM", None, &[root]);
        }
        let live = wait_gone(child, pids, if running { 4 } else { 1 }).await;
        if !live.is_empty() || group_alive() {
            signal_all("TERM", Some(root), &live);
            let live = wait_gone(child, pids, 2).await;
            if !live.is_empty() || group_alive() {
                signal_all("KILL", Some(root), &live);
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (root, &pids);
        let _ = child.kill().await;
    }
    let _ = child.wait().await;
}

#[cfg(unix)]
fn signal_all(sig: &str, group: Option<u32>, pids: &[u32]) {
    let mut args = vec![format!("-{sig}"), "--".to_owned()];
    args.extend(group.map(|g| format!("-{g}")));
    args.extend(pids.iter().map(u32::to_string));
    let _ = std::process::Command::new("kill").args(&args).stderr(std::process::Stdio::null()).status();
}

/// Every process on the machine as (pid, parent pid).
fn ps_table() -> Vec<(u32, u32)> {
    let Ok(out) = std::process::Command::new("ps").args(["-A", "-o", "pid=", "-o", "ppid="]).output() else { return vec![] };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace().map(str::parse::<u32>);
            Some((it.next()?.ok()?, it.next()?.ok()?))
        })
        .collect()
}

/// `root` and everything below it that is still running.
fn descendants(table: &[(u32, u32)], root: u32) -> Vec<u32> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        out.extend(table.iter().filter(|(c, pp)| *pp == p && *c != p && !out.contains(c)).map(|(c, _)| *c).collect::<Vec<_>>());
        i += 1;
    }
    out.retain(|p| table.iter().any(|(c, _)| c == p));
    out
}

/// NODE_OPTIONS for the program: Glint's shim first, unless it is there already.
fn node_options(current: Option<&str>, shim: Option<&Path>) -> Option<String> {
    let current = current.unwrap_or("").trim();
    if current.contains("global.mjs") {
        return None;
    }
    let url = crate::install::file_url(shim?);
    Some(if current.is_empty() { format!("--import={url}") } else { format!("--import={url} {current}") })
}

#[derive(Debug, PartialEq)]
struct Line {
    title: String,
    at: String,
    count: usize,
}

/// The run's failures, one line per problem (same signature), in the order they first happened.
fn summarize(events: &[Envelope], pids: &HashSet<u32>) -> Vec<Line> {
    let mut by_sig: BTreeMap<String, usize> = BTreeMap::new();
    let mut lines: Vec<Line> = Vec::new();
    for e in events {
        if !e.origin.pid.is_some_and(|p| pids.contains(&p)) || !glint_core::grouping::is_failure(e) {
            continue;
        }
        let sig = glint_core::grouping::signature(e);
        if let Some(&i) = by_sig.get(&sig) {
            lines[i].count += 1;
            continue;
        }
        let file = e.origin.file.as_deref().map(|f| f.rsplit(['/', '\\']).next().unwrap_or(f).to_owned());
        let mut at: Vec<String> = Vec::new();
        if let Some(t) = &e.origin.thread {
            at.push(t.clone());
        }
        match (file, e.origin.line) {
            (Some(f), Some(l)) => at.push(format!("{f}:{l}")),
            (Some(f), None) => at.push(f),
            _ => {}
        }
        by_sig.insert(sig, lines.len());
        lines.push(Line { title: glint_core::grouping::title(e), at: at.join(", "), count: 1 });
    }
    lines
}

fn print_summary(lines: &[Line], base: &str) {
    if lines.is_empty() {
        eprintln!("glint run: no failures recorded");
        return;
    }
    let n: usize = lines.iter().map(|l| l.count).sum();
    eprintln!("glint run: {n} failure{} recorded:", if n == 1 { "" } else { "s" });
    for l in lines.iter().take(10) {
        let title: String = l.title.chars().take(160).collect();
        let times = if l.count > 1 { format!(" ×{}", l.count) } else { String::new() };
        let at = if l.at.is_empty() { String::new() } else { format!("  ({})", l.at) };
        eprintln!("  {title}{times}{at}");
    }
    if lines.len() > 10 {
        eprintln!("  … and {} more", lines.len() - 10);
    }
    eprintln!("glint run: stack and values with glint_last_error, or in Glint at {base}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descendants_follow_parent_pids_only() {
        let table = [(1, 0), (10, 1), (11, 10), (12, 11), (13, 10), (20, 1), (21, 20)];
        let mut d = descendants(&table, 10);
        d.sort_unstable();
        assert_eq!(d, vec![10, 11, 12, 13]);
        assert!(descendants(&table, 99).is_empty(), "a pid that is gone has nothing left to stop");
    }

    #[test]
    fn shim_goes_first_unless_present() {
        let shim = Path::new("/h/.glint/sdk/js/global.mjs");
        assert_eq!(node_options(None, Some(shim)).as_deref(), Some("--import=file:///h/.glint/sdk/js/global.mjs"));
        assert_eq!(node_options(Some("--max-old-space-size=100"), Some(shim)).as_deref(), Some("--import=file:///h/.glint/sdk/js/global.mjs --max-old-space-size=100"));
        assert_eq!(node_options(Some("--import=file:///x/global.mjs"), Some(shim)), None);
        assert_eq!(node_options(Some("--trace-warnings"), None), None);
    }

    fn ev(pid: u32, class: &str, file: &str, line: u32, thread: &str) -> Envelope {
        serde_json::from_value(serde_json::json!({
            "v": 1, "id": "01", "ts": "2026-11-28T10:00:00Z", "run": "js-1", "project": "p", "kind": "core.exception",
            "payload": {"class": class, "message": "boom"},
            "origin": {"pid": pid, "file": file, "line": line, "thread": thread, "fn": "f"}
        }))
        .unwrap()
    }

    #[test]
    fn summary_groups_by_problem_and_keeps_to_our_processes() {
        let pids = HashSet::from([5, 6]);
        let events = [
            ev(5, "TypeError", "/app/renderer.js", 4, "renderer"),
            ev(6, "TypeError", "/app/renderer.js", 4, "renderer"),
            ev(5, "Error", "/app/main.js", 10, "main"),
            ev(7, "Error", "/other/app.js", 1, "main"),
        ];
        let lines = summarize(&events, &pids);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], Line { title: "TypeError: boom".into(), at: "renderer, renderer.js:4".into(), count: 2 });
        assert_eq!(lines[1].at, "main, main.js:10");
    }

    #[test]
    fn endings_read_plainly() {
        assert_eq!(ending(End::Limit, 20.2, 20), "stopped at the time limit (20 s)");
        assert_eq!(ending(End::Exited(3), 1.04, 0), "exited with status 3 after 1.0 s");
    }
}
