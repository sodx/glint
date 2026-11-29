//! `glint run`: run a program for a while the way a coding agent needs it, and say what failed.
//!
//! ```text
//! glint run --timeout 20 -- npx electron .      # an Electron app, hidden, for 20 s
//! glint run -- npm test                          # any program: its failures, summed up
//! glint run --no-parse -- npm start              # don't read its output
//! ```
//!
//! Everything the program and the processes it starts send goes into one Glint run (`GLINT_RUN`).
//! For a test command: when Glint's runner hooks reported (pytest, unittest, jest, vitest, mocha,
//! node --test, PHPUnit), that is it; else JUnit XML files the command wrote are read, else the
//! common FAIL and summary lines of its output, and the run gets a test summary
//! (`crate::testrun`). Output is echoed byte for byte; `--no-parse` leaves it unread (and a
//! terminal program keeps its terminal).
//!
//! The program runs in a process group of its own with Glint in PHP, Python and Node, from this
//! build's copy of the SDKs (`kit`, the variables `glint env` prints): no `glint install` needed.
//! For Electron apps in development the shim then
//! keeps every window hidden and unfocused and gives the app a temporary userData folder
//! (`GLINT_ELECTRON_HIDDEN`, `GLINT_ELECTRON_USER_DATA`, see sdks/js/src/electron.js); `--show`
//! leaves windows alone. At the time limit, on Ctrl-C, or when the program exits, whatever it
//! started is stopped: SIGTERM, then SIGKILL after a grace period, sent only to the program's
//! own process group and the processes it started (found by parent pid), never anything else.
//!
//! Then one short summary on stderr: the failures Glint recorded from those processes while it
//! ran, grouped like Problems. Exit status: the program's own when it failed, else 1 when Glint
//! recorded a failure, else 0 (also when the time limit stopped it). 130 after Ctrl-C. A test
//! command that passed exits 0 even with failures inside: those are expected in tests, and the
//! summary says so.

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
    /// Don't read the output for test results.
    pub no_parse: bool,
    /// The run everything goes into, and the base of the test events sent from the output.
    pub run: crate::lines::Base,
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
    let started_at = std::time::SystemTime::now();
    let since = chrono::Utc::now();
    let (end, pids, scan) = rt.block_on(supervise(base, a, &user_data));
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

    // Test results Glint's hooks did not see: from JUnit files, else the output.
    let tests = !a.no_parse && cursor.is_some() && crate::testrun::report(base, &a.run, &crate::client::Client::new(base), &scan, started_at, took);
    // A test command that passed: what failed inside it is what the tests made fail on purpose
    // (a stub answering 401, a dead port), the same "expected in tests" the window shows.
    let expected = tests && end == End::Exited(0);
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
                // Ours: the program's processes, and this one (test results read from its output).
                let mut pids = pids.clone();
                pids.insert(std::process::id());
                let lines = summarize(&events, &pids);
                failed = lines.iter().map(|l| l.count).sum::<usize>();
                print_summary(&lines, base, expected);
            }
            None => eprintln!("glint run: could not read what Glint recorded from {base}"),
        }
    }
    let code = match end {
        End::Interrupted => 130,
        End::Exited(c) if c != 0 => c,
        _ if failed > 0 && !expected => 1,
        _ => 0,
    };
    ExitCode::from(u8::try_from(code.clamp(0, 255)).unwrap_or(1))
}

/// The program's arguments, with `php -r CODE` given the SDK first: PHP applies
/// auto_prepend_file only to a script file, never to `-r` code, so glint() would be undefined.
fn php_inline(command: &[String], kit: Option<&Path>) -> Vec<String> {
    let mut args: Vec<String> = command[1..].to_vec();
    let is_php = Path::new(&command[0]).file_name().and_then(|n| n.to_str()).is_some_and(|n| n == "php" || (n.starts_with("php") && n[3..].chars().all(|c| c.is_ascii_digit() || c == '.')));
    let Some(autoload) = kit.map(|k| k.join("php/autoload.php")) else { return args };
    if !is_php {
        return args;
    }
    if let Some(i) = args.iter().position(|x| x == "-r")
        && let Some(code) = args.get(i + 1)
    {
        let path = autoload.to_string_lossy().replace('\\', "\\\\").replace('\'', "\\'");
        args[i + 1] = format!("if (is_file('{path}')) {{ include_once '{path}'; }} {code}");
    }
    args
}

fn ending(end: End, took: f64, limit: u64) -> String {
    match end {
        End::Exited(0) => format!("exited after {took:.1} s"),
        End::Exited(c) => format!("exited with status {c} after {took:.1} s"),
        End::Limit => format!("stopped at the time limit ({limit} s)"),
        End::Interrupted => format!("interrupted after {took:.1} s"),
    }
}

/// Runs the program and watches it; returns how it ended, every pid it had and what its output
/// said about tests.
async fn supervise(base: &str, a: &Args, user_data: &Path) -> (std::io::Result<End>, HashSet<u32>, crate::testrun::OutputScan) {
    let mut cmd = tokio::process::Command::new(&a.command[0]);
    cmd.args(php_inline(&a.command, kit().ok().as_deref()));
    cmd.env("GLINT_RUN", &a.run.run);
    if !a.no_parse {
        cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    }
    match kit() {
        Ok(kit) => {
            cmd.envs(program_env(&kit, base, a.project.clone(), |k| std::env::var(k).ok()));
        }
        Err(e) => {
            eprintln!("glint run: {e}; running without Glint's SDKs");
            cmd.env("GLINT_URL", base);
        }
    }
    if !a.show {
        cmd.env("GLINT_ELECTRON_HIDDEN", "1").env("GLINT_ELECTRON_USER_DATA", user_data);
    }
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (Err(e), HashSet::new(), crate::testrun::OutputScan::default()),
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let mut readers = Vec::new();
    if let Some(out) = child.stdout.take() {
        readers.push(tokio::spawn(echo(out, false, tx.clone())));
    }
    if let Some(err) = child.stderr.take() {
        readers.push(tokio::spawn(echo(err, true, tx.clone())));
    }
    drop(tx);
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
    // The output is complete once the program's tree is gone (a helper may have held a pipe).
    for r in readers {
        let _ = tokio::time::timeout(Duration::from_secs(2), r).await;
    }
    let mut scan = crate::testrun::OutputScan::default();
    while let Ok(line) = rx.try_recv() {
        scan.line(&line);
    }
    (end, pids, scan)
}

/// Copies one of the program's streams to ours byte for byte, and its lines to `tx`.
async fn echo(stream: impl tokio::io::AsyncRead + Unpin, to_err: bool, tx: tokio::sync::mpsc::UnboundedSender<String>) {
    use std::io::Write;
    use tokio::io::AsyncBufReadExt;
    let mut r = tokio::io::BufReader::new(stream);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match r.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        // a closed terminal stops nothing
        let _ = if to_err {
            let mut o = std::io::stderr().lock();
            o.write_all(&buf).and_then(|()| o.flush())
        } else {
            let mut o = std::io::stdout().lock();
            o.write_all(&buf).and_then(|()| o.flush())
        };
        let _ = tx.send(String::from_utf8_lossy(&buf).trim_end_matches(['\n', '\r']).to_owned());
    }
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

// ---------------------------------------------------------------- Glint for one command

/// Where this build's copy of the SDKs lives: a cache folder named by version and content, written
/// on first use (`glint run`, `glint env`). Nothing on the machine changes otherwise: no shell
/// profile, no PHP ini, no Python .pth, no agent settings. `glint install` is not needed.
pub fn kit() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("HOME is not set")?;
    let cache = match std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x),
        None if cfg!(target_os = "macos") => home.join("Library/Caches"),
        None => home.join(".cache"),
    };
    let dir = cache.join("glint").join(format!("sdk-{}-{}", env!("CARGO_PKG_VERSION"), crate::docker::kit_hash()));
    // `complete` is written last: a copy cut short (a full disk, a crash) is written again.
    if dir.join("complete").is_file() {
        // used now: `prune_kits` of another build leaves it alone
        let _ = std::fs::File::options().append(true).open(dir.join("complete")).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        return Ok(dir);
    }
    prune_kits(&cache.join("glint"), &dir);
    // Written next to its final place and renamed, so a run never sees half a copy.
    let tmp = dir.with_extension(format!("tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    crate::docker::write_kit(&tmp, &dir.to_string_lossy())?;
    std::fs::write(tmp.join("complete"), env!("CARGO_PKG_VERSION")).map_err(|e| format!("writing {}: {e}", tmp.display()))?;
    if std::fs::rename(&tmp, &dir).is_err() && !dir.join("complete").is_file() {
        // A copy cut short is in the way (no `complete`); a whole one from a run started at the
        // same moment is kept.
        let _ = std::fs::remove_dir_all(&dir);
        if let Err(e) = std::fs::rename(&tmp, &dir)
            && !dir.join("complete").is_file()
        {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(format!("writing {}: {e}", dir.display()));
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(dir)
}

/// Removes the SDK copies of other builds and leftovers of interrupted writes (`*.tmp-<pid>`)
/// not used for a day, so a `glint run` of another version that runs now keeps its copy.
fn prune_kits(glint_cache: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(glint_cache) else { return };
    let day = std::time::Duration::from_secs(86_400);
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let used = std::fs::metadata(p.join("complete")).or_else(|_| e.metadata()).and_then(|m| m.modified());
        let old = used.ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > day);
        if p != keep && name.starts_with("sdk-") && old {
            let _ = std::fs::remove_dir_all(&p);
        }
    }
}

/// The variables that give one command Glint in PHP, Python and Node, from the copy in `kit`;
/// `current` reads the caller's environment, whose values are kept after Glint's.
pub fn program_env(kit: &Path, base: &str, project: Option<String>, current: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut v = vec![("GLINT_URL".to_owned(), base.to_owned())];
    let project = project.or_else(|| current("GLINT_PROJECT")).or_else(|| std::env::current_dir().ok().map(|d| crate::docker::project_name(&d)));
    if let Some(p) = project {
        v.push(("GLINT_PROJECT".to_owned(), p));
    }
    if let Some(n) = node_options(current("NODE_OPTIONS").as_deref(), Some(&kit.join("js/global.mjs"))) {
        v.push(("NODE_OPTIONS".to_owned(), n));
    }
    let py = kit.join("python").to_string_lossy().into_owned();
    v.push(("PYTHONPATH".to_owned(), match current("PYTHONPATH").filter(|p| !p.is_empty()) {
        Some(p) if p.split(':').any(|x| x == py) => p,
        Some(p) => format!("{py}:{p}"),
        None => py,
    }));
    // A leading ":" keeps PHP's own scan folder; Glint's ini adds the prepend file.
    let ini = kit.join("php/conf.d").to_string_lossy().into_owned();
    v.push(("PHP_INI_SCAN_DIR".to_owned(), match current("PHP_INI_SCAN_DIR") {
        Some(p) if p.split(':').any(|x| x == ini) => p,
        Some(p) => format!("{p}:{ini}"),
        None => format!(":{ini}"),
    }));
    v
}

/// `glint env`: the same variables as shell lines, for `eval "$(glint env)"` in one terminal.
pub fn print_env(base: &str, project: Option<String>, shell: Option<&str>) -> Result<(), String> {
    let kit = kit()?;
    let fish = shell.map_or_else(|| std::env::var("SHELL").is_ok_and(|s| s.ends_with("/fish")), |s| s == "fish");
    print!("{}", render_env(&program_env(&kit, base, project, |k| std::env::var(k).ok()), fish));
    Ok(())
}

fn render_env(vars: &[(String, String)], fish: bool) -> String {
    let q = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let mut out = String::from("# Glint for this shell only (glint env); nothing else on the machine changes.\n");
    for (k, v) in vars {
        if fish {
            out.push_str(&format!("set -gx {k} {}\n", q(v).replace("'\\''", "\\'")));
        } else {
            out.push_str(&format!("export {k}={}\n", q(v)));
        }
    }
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

fn print_summary(lines: &[Line], base: &str, expected: bool) {
    if lines.is_empty() {
        eprintln!("glint run: no failures recorded");
        return;
    }
    let n: usize = lines.iter().map(|l| l.count).sum();
    let s = if n == 1 { "" } else { "s" };
    if expected {
        eprintln!("glint run: the tests passed; {n} failure{s} inside them, expected in tests (exit status 0):");
    } else {
        eprintln!("glint run: {n} failure{s} recorded:");
    }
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
    fn php_r_code_gets_the_sdk_first() {
        let cmd = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let kit = Path::new("/k");
        let out = php_inline(&cmd(&["php", "-r", "glint(1);"]), Some(kit));
        assert_eq!(out, cmd(&["-r", "if (is_file('/k/php/autoload.php')) { include_once '/k/php/autoload.php'; } glint(1);"]));
        assert!(php_inline(&cmd(&["php8.2", "-r", "x();"]), Some(kit))[1].starts_with("if (is_file"));
        assert_eq!(php_inline(&cmd(&["php", "run.php"]), Some(kit)), cmd(&["run.php"]), "a script file gets the prepend anyway");
        assert_eq!(php_inline(&cmd(&["node", "-r", "x"]), Some(kit)), cmd(&["-r", "x"]));
        assert_eq!(php_inline(&cmd(&["phpunit", "-r", "x"]), Some(kit)), cmd(&["-r", "x"]));
    }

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
    fn one_command_gets_glint_in_every_language_and_keeps_its_own_values() {
        let kit = Path::new("/c/glint/sdk-1");
        let cur = |k: &str| match k {
            "NODE_OPTIONS" => Some("--max-old-space-size=100".to_owned()),
            "PYTHONPATH" => Some("/app/lib".to_owned()),
            _ => None,
        };
        let v: std::collections::HashMap<String, String> = program_env(kit, "http://127.0.0.1:23600", Some("shop".into()), cur).into_iter().collect();
        assert_eq!(v["GLINT_PROJECT"], "shop");
        assert_eq!(v["NODE_OPTIONS"], "--import=file:///c/glint/sdk-1/js/global.mjs --max-old-space-size=100");
        assert_eq!(v["PYTHONPATH"], "/c/glint/sdk-1/python:/app/lib");
        assert_eq!(v["PHP_INI_SCAN_DIR"], ":/c/glint/sdk-1/php/conf.d");
        // Run twice (glint env, then glint run in that shell): nothing doubles.
        let again: std::collections::HashMap<String, String> = program_env(kit, "u", None, |k| v.get(k).cloned()).into_iter().collect();
        assert!(!again.contains_key("NODE_OPTIONS"));
        assert_eq!(again["PYTHONPATH"], v["PYTHONPATH"]);
        assert_eq!(again["PHP_INI_SCAN_DIR"], v["PHP_INI_SCAN_DIR"]);
        assert_eq!(again["GLINT_PROJECT"], "shop");
    }

    #[test]
    fn env_lines_quote_for_each_shell() {
        let vars = vec![("GLINT_PROJECT".to_owned(), "it's".to_owned())];
        assert!(render_env(&vars, false).contains("export GLINT_PROJECT='it'\\''s'\n"));
        assert!(render_env(&vars, true).contains("set -gx GLINT_PROJECT 'it\\'s'\n"));
    }

    #[test]
    fn endings_read_plainly() {
        assert_eq!(ending(End::Limit, 20.2, 20), "stopped at the time limit (20 s)");
        assert_eq!(ending(End::Exited(3), 1.04, 0), "exited with status 3 after 1.0 s");
    }
}
