//! How events group, so that what needs attention reads as a short list:
//!
//! - a **failure** is a program's error: level error or worse, not bookkeeping and not a coding
//!   agent's own tool call (an agent's failed `Bash` command is the agent's business, shown in
//!   the Agents area);
//! - failures with the same **signature** are one problem: an exception's class and the app frame
//!   it was thrown from, else the message with its numbers and quoted values blanked out, and
//!   where it was reported;
//! - a **system crash** is an exception thrown entirely inside system tools (Homebrew, `/usr`,
//!   interpreter frameworks): not recorded unless the settings ask for it;
//! - every run has a **kind**, from what its events say: a request, a job or worker, a script or
//!   test, a browser page, or an agent session;
//! - every project has a **kind** ([`catalog`]): a git repository, a project the client named, a
//!   folder elsewhere, a system tool's, or one with only agent sessions in it.
//!
//! Only paths, kinds and levels: no language or framework.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use glint_protocol::{Envelope, Level};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use crate::RunSummary;

/// Kinds that change other events, not things that happened.
pub const BOOKKEEPING: &[&str] = &["core.update", "ctl.resume"];

/// An event a coding agent's hooks or Glint's own MCP tools sent (`origin.lang = "agent"`).
pub fn is_agent(e: &Envelope) -> bool {
    e.origin.lang.as_deref() == Some("agent")
}

/// A program failure (see the module docs).
pub fn is_failure(e: &Envelope) -> bool {
    e.level() >= Level::Error && !BOOKKEEPING.contains(&e.kind.as_str()) && !is_agent(e)
}

/// Code that belongs to the machine, not to a project: package managers' and the OS's own
/// folders and interpreter installations.
pub fn is_system_path(p: &str) -> bool {
    let lower = p.replace('\\', "/").to_ascii_lowercase();
    const PREFIXES: &[&str] = &[
        "/usr/", "/bin/", "/sbin/", "/system/", "/library/", "/applications/", "/opt/homebrew/", "/opt/local/",
        "/nix/store/", "c:/windows/", "c:/program files",
    ];
    const PARTS: &[&str] = &[
        ".framework/", "/homebrew/cellar/", "/linuxbrew/", "/.pyenv/versions/", "/.rbenv/versions/", "/.nvm/versions/",
        "/.volta/tools/", "/.asdf/installs/", "/.rustup/toolchains/", "/.local/share/uv/python/", "/.local/pipx/",
        "/.local/share/mise/installs/",
    ];
    PREFIXES.iter().any(|x| lower.starts_with(x)) || PARTS.iter().any(|x| lower.contains(x))
}

/// A runtime's own code with no file on disk (`node:internal/…`, `node:net`, `<frozen runpy>`):
/// never where the user's code failed, but not a system tool either. A Node script that fails
/// with `Cannot find module` has nothing but these in its stack, and it is the user's failure.
pub fn is_runtime_internal(p: &str) -> bool {
    p.starts_with("node:") || p.starts_with("internal/") || p.starts_with("<frozen ")
}

/// The project throwaway inline code lands in: a heredoc piped into an interpreter, a one-liner
/// passed with `-c`, `-e` or `-r`, a REPL. It is not the program of the folder it ran in, so its
/// failures are not that repository's problems; the project is a folder elsewhere.
pub const INLINE_PROJECT: &str = "inline code";

/// A file name runtimes give code that has no file: `<stdin>`, `<string>`, `<console>`,
/// `[eval]`, `[stdin]`, `Command line code`, `Standard input code`, `-` (with or without the
/// working directory in front).
pub fn is_inline_code(file: &str) -> bool {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file).trim();
    let name = name.split_once(':').map_or(name, |(n, _)| n); // `<stdin>:3` from a joined location
    matches!(
        name,
        "<stdin>" | "<string>" | "<console>" | "<input>" | "[eval]" | "[eval]-wrapper" | "[stdin]" | "Command line code" | "Standard input code" | "-"
    ) || name.starts_with("<ipython-input-")
}

/// Glint's own SDK files, where its global handlers report from.
pub fn is_glint_path(f: &str) -> bool {
    f.contains("/.glint/sdk/") || f.contains("\\.glint\\sdk\\")
}

/// An exception whose every frame is system code (runtime internals aside, and at least one in a
/// system folder): a system tool crashed on its own. A script of the user's that fails inside the
/// standard library is not one (its own frame is in the stack), nor is one with runtime internals
/// only (a Node script whose module is missing).
pub fn is_system_crash(kind: &str, payload: &Value, file: Option<&str>) -> bool {
    if kind != "core.exception" {
        return false;
    }
    let frames: Vec<&str> = payload
        .get("frames")
        .and_then(Value::as_array)
        .map(|fs| fs.iter().filter_map(|f| f.get("file").and_then(Value::as_str)).filter(|f| !f.is_empty() && !is_glint_path(f)).collect())
        .unwrap_or_default();
    if frames.is_empty() {
        return file.is_some_and(|f| !is_glint_path(f) && is_system_path(f));
    }
    frames.iter().all(|f| is_system_path(f) || is_runtime_internal(f)) && frames.iter().any(|f| is_system_path(f))
}

static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"'[^']*'|"[^"]*"|`[^`]*`"#).expect("regex"));
static HEXISH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:0x)?[0-9a-fA-F]{8,}(?:-[0-9a-fA-F]{4,})*\b").expect("regex"));
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").expect("regex"));

/// A message with what changes between occurrences blanked: `Cart 771 not found for 'bob'` and
/// `Cart 9 not found for 'ann'` are both `Cart # not found for ?`.
pub fn template(msg: &str) -> String {
    let first = msg.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    let t = QUOTED.replace_all(first, "?");
    let t = HEXISH.replace_all(&t, "#");
    let t = NUMBER.replace_all(&t, "#");
    t.chars().take(300).collect()
}

/// What a failure says, for its title and signature: the message, the error, the reason.
fn message(e: &Envelope) -> String {
    let p = &e.payload;
    for k in ["message", "error", "reason", "title", "name", "status"] {
        match p.get(k) {
            Some(Value::String(s)) if !s.is_empty() => return s.clone(),
            Some(Value::Object(o)) => {
                if let Some(Value::String(s)) = o.get("message") {
                    return s.clone();
                }
            }
            Some(v @ Value::Number(_)) => return format!("{k} {v}"),
            _ => {}
        }
    }
    match p {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string().chars().take(200).collect(),
    }
}

/// The failure's signature: failures with the same one are the same problem. A short hex hash.
pub fn signature(e: &Envelope) -> String {
    let at = match (&e.origin.file, &e.origin.function, e.origin.line) {
        (Some(f), Some(func), _) => format!("{f}#{func}"),
        (Some(f), None, Some(l)) => format!("{f}:{l}"),
        (Some(f), None, None) => f.clone(),
        (None, ..) => String::new(),
    };
    let what = if e.kind == "core.exception" {
        e.payload.get("class").and_then(Value::as_str).unwrap_or("Exception").to_owned()
    } else {
        let url = e.payload.get("url").and_then(Value::as_str).map(|u| template(u.split(['?', '#']).next().unwrap_or(u)));
        format!("{} {}{}", e.kind, template(&message(e)), url.map(|h| format!(" {h}")).unwrap_or_default())
    };
    format!("{:016x}", fnv1a(&format!("{what}\u{1f}{at}")))
}

/// Where a failure was thrown: its first frame outside libraries, else where it was reported.
pub fn throw_site(e: &Envelope) -> (Option<String>, Option<u32>) {
    let frame = e.payload.get("frames").and_then(Value::as_array).and_then(|fs| fs.iter().find(|f| f.get("vendor") != Some(&Value::Bool(true)) && f.get("file").is_some_and(Value::is_string)));
    match frame {
        Some(f) => (f.get("file").and_then(Value::as_str).map(str::to_owned), f.get("line").and_then(Value::as_u64).and_then(|l| u32::try_from(l).ok())),
        None => (e.origin.file.clone(), e.origin.line),
    }
}

/// What a problem is called: `KeyError: 'sku'`, else its message.
pub fn title(e: &Envelope) -> String {
    let first = |s: &str| s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().chars().take(200).collect::<String>();
    if e.kind == "core.exception" {
        let class = e.payload.get("class").and_then(Value::as_str).unwrap_or("Exception");
        let msg = first(e.payload.get("message").and_then(Value::as_str).unwrap_or(""));
        return if msg.is_empty() { class.to_owned() } else { format!("{class}: {msg}") };
    }
    let m = first(&message(e));
    if m.is_empty() { e.kind.clone() } else { m }
}

fn fnv1a(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

static METHOD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS) \S").expect("regex"));
/// A test run's summary, the name of its root measure: "pytest: 2 failed, 41 passed in 3.2 s".
static TESTLIKE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w:. -]{1,60}: (?:no tests|\d+ (?:failed|errors|passed|skipped))(?:, \d+ \w+)* in [\d.]+ s$").expect("regex"));
static JOBLIKE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(jobs?|queues?|workers?|cron|schedule[dr]?|consumers?|tasks?|listeners?|daemon)\b").expect("regex"));

/// What kind of run this is, from what its events say: `request`, `job` (jobs and workers),
/// `test` (a test runner's run, named by its summary), `script`, `browser` or `agent`.
pub fn run_kind(r: &RunSummary) -> &'static str {
    if r.agent {
        return "agent";
    }
    if r.runtime.as_deref() == Some("browser") || r.file.as_deref().is_some_and(|f| f.starts_with("http://") || f.starts_with("https://")) {
        return "browser";
    }
    let said = [r.name.as_deref(), r.head.as_deref()];
    if said.iter().flatten().any(|s| METHOD.is_match(s)) {
        return "request";
    }
    if r.name.as_deref().is_some_and(|n| TESTLIKE.is_match(n)) {
        return "test";
    }
    if said.iter().flatten().any(|s| JOBLIKE.is_match(s)) {
        return "job";
    }
    "script"
}

/// Per-project choices made in the project menu.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ProjectPrefs {
    pub pinned: bool,
    pub hidden: bool,
    /// The test runner chosen for this project's regression tests; `None`: Glint decides
    /// (`glint_env::detect::runners`).
    pub runner: Option<String>,
}

/// One project in the menu.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectInfo {
    pub project: String,
    /// `repo` (a git repository), `named` (the client named it, no folder known), `elsewhere` (a
    /// folder outside any repository), `system` (every run failed inside system code: events
    /// recorded before system code stopped naming projects) or `agent` (only coding-agent sessions).
    pub kind: &'static str,
    /// Program runs (not agent sessions).
    pub runs: u64,
    /// Program runs with at least one failure.
    pub failing: u64,
    /// Open problems: failure signatures seen in the last [`OPEN_DAYS`] days.
    pub problems: u64,
    /// Coding-agent sessions recorded in it.
    pub sessions: u64,
    /// Newest activity: of a program run, else of an agent session.
    pub last: String,
    /// Other project names whose events are shown as part of this one (a web server's runs from
    /// a subfolder of the site, such as WordPress's `wp-admin`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub includes: Vec<String>,
    pub pinned: bool,
    pub hidden: bool,
}

/// How long a problem stays open without a new occurrence.
pub const OPEN_DAYS: i64 = 7;

/// Every project with what the project menu shows, plus which names fold into which.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub projects: Vec<ProjectInfo>,
    /// Folded name → the project it is shown in.
    pub folded: HashMap<String, String>,
}

impl Catalog {
    /// The names whose events make up `project` (itself first).
    pub fn members(&self, project: &str) -> Vec<String> {
        let canonical = self.canonical(project);
        let mut out = vec![canonical.to_owned()];
        if let Some(p) = self.projects.iter().find(|p| p.project == canonical) {
            out.extend(p.includes.iter().cloned());
        }
        out
    }
    /// The project a name is shown in.
    pub fn canonical<'a>(&'a self, project: &'a str) -> &'a str {
        self.folded.get(project).map(String::as_str).unwrap_or(project)
    }
    pub fn get(&self, project: &str) -> Option<&ProjectInfo> {
        let c = self.canonical(project);
        self.projects.iter().find(|p| p.project == c)
    }
}

/// Builds the catalog from every run, the open problems (`(project, signature)` pairs), the menu
/// choices and a repository lookup (`dir → repository name`, [`crate::project::resolve`] in
/// production).
pub fn catalog(
    runs: &[RunSummary],
    problems: &[(String, String)],
    prefs: &HashMap<String, ProjectPrefs>,
    repo_of: &mut dyn FnMut(&str) -> Option<String>,
) -> Catalog {
    struct Acc<'a> {
        program: Vec<&'a RunSummary>,
        sessions: u64,
        last_program: String,
        last_any: String,
    }
    let mut by: BTreeMap<&str, Acc> = BTreeMap::new();
    for r in runs {
        let a = by.entry(r.project.as_str()).or_insert_with(|| Acc { program: Vec::new(), sessions: 0, last_program: String::new(), last_any: String::new() });
        if r.agent {
            a.sessions += 1;
        } else {
            if r.last > a.last_program {
                a.last_program = r.last.clone();
            }
            a.program.push(r);
        }
        if r.last > a.last_any {
            a.last_any = r.last.clone();
        }
    }
    let absolute = |f: &str| f.starts_with('/') || f.contains(":\\");
    let dir_of = |r: &RunSummary| -> Option<String> {
        r.file.as_deref().filter(|f| absolute(f)).and_then(|f| f.rsplit_once(['/', '\\']).map(|(d, _)| d.to_owned()))
    };
    let mut kinds: HashMap<&str, &'static str> = HashMap::new();
    for (name, a) in &by {
        let kind = if a.program.is_empty() {
            "agent"
        } else if a.program.iter().all(|r| r.file.as_deref().is_some_and(is_system_path)) {
            "system"
        } else if a.program.iter().any(|r| r.worktree.is_some()) {
            "repo"
        } else {
            let mut dirs: Vec<String> = Vec::new();
            for r in &a.program {
                for d in [dir_of(r), r.cwd.clone()].into_iter().flatten() {
                    if !dirs.contains(&d) && !is_system_path(&format!("{d}/")) {
                        dirs.push(d);
                    }
                }
                if dirs.len() >= 12 {
                    break;
                }
            }
            if dirs.iter().any(|d| repo_of(d).as_deref() == Some(*name)) {
                "repo"
            } else if a.program.iter().all(|r| r.cwd.is_none() && !r.file.as_deref().is_some_and(absolute)) {
                "named"
            } else {
                "elsewhere"
            }
        };
        kinds.insert(name, kind);
    }
    // A folder outside any repository whose runs came from the same process as another project's,
    // run from a folder above it (a web server serving the site root and its wp-admin), is part of
    // that project.
    let procs = |a: &Acc| -> HashSet<(String, u32)> { a.program.iter().filter_map(|r| Some((r.host.clone().unwrap_or_default(), r.pid?))).collect() };
    let cwds = |a: &Acc| -> HashSet<String> { a.program.iter().filter_map(|r| r.cwd.clone()).collect() };
    let below = |d: &str, up: &str| d.len() > up.len() && d.starts_with(up) && matches!(d.as_bytes()[up.len()], b'/' | b'\\');
    let mut folded: HashMap<String, String> = HashMap::new();
    for (name, a) in &by {
        if kinds[name] != "elsewhere" {
            continue;
        }
        let (mine, my_dirs) = (procs(a), cwds(a));
        if mine.is_empty() {
            continue;
        }
        let parent = by.iter().find(|(other, b)| {
            *other != name
                && matches!(kinds[*other], "repo" | "named" | "elsewhere")
                && !procs(b).is_disjoint(&mine)
                && cwds(b).iter().any(|up| my_dirs.iter().any(|d| below(d, up)))
        });
        if let Some((p, _)) = parent {
            folded.insert((*name).to_owned(), (*p).to_owned());
        }
    }
    // A project folded into one that is itself folded goes to the top one.
    let top = |n: &str| -> String {
        let mut c = n.to_owned();
        for _ in 0..8 {
            match folded.get(&c) {
                Some(p) if p != n => c = p.clone(),
                _ => break,
            }
        }
        c
    };
    let folded: HashMap<String, String> = folded.keys().map(|k| (k.clone(), top(k))).filter(|(k, v)| k != v).collect();
    let mut sigs: HashMap<String, HashSet<&str>> = HashMap::new();
    for (p, s) in problems {
        let c = folded.get(p).cloned().unwrap_or_else(|| p.clone());
        sigs.entry(c).or_default().insert(s.as_str());
    }
    let mut out: Vec<ProjectInfo> = Vec::new();
    for (name, a) in &by {
        if folded.contains_key(*name) {
            continue;
        }
        let mut info = ProjectInfo {
            project: (*name).to_owned(),
            kind: kinds[name],
            runs: a.program.len() as u64,
            failing: a.program.iter().filter(|r| r.errors > 0).count() as u64,
            problems: sigs.get(*name).map_or(0, |s| s.len() as u64),
            sessions: a.sessions,
            last: if a.last_program.is_empty() { a.last_any.clone() } else { a.last_program.clone() },
            includes: Vec::new(),
            pinned: false,
            hidden: false,
        };
        for (child, parent) in &folded {
            if parent == name
                && let Some(b) = by.get(child.as_str())
            {
                info.includes.push(child.clone());
                info.runs += b.program.len() as u64;
                info.failing += b.program.iter().filter(|r| r.errors > 0).count() as u64;
                info.sessions += b.sessions;
                if b.last_program > info.last {
                    info.last = b.last_program.clone();
                }
            }
        }
        info.includes.sort();
        if let Some(p) = prefs.get(*name) {
            info.pinned = p.pinned;
            info.hidden = p.hidden;
        }
        out.push(info);
    }
    out.sort_by(|a, b| b.last.cmp(&a.last).then_with(|| a.project.cmp(&b.project)));
    Catalog { projects: out, folded }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Normaliser;
    use glint_protocol::{BodyFormat, parse_body};

    fn ev(json: &str) -> Envelope {
        let inc = parse_body(json.as_bytes(), BodyFormat::Json).unwrap().remove(0).unwrap();
        Normaliser::new().normalise(inc, chrono::Utc::now())
    }

    #[test]
    fn agent_tool_errors_and_bookkeeping_are_not_failures() {
        assert!(is_failure(&ev(r#"{"kind":"core.exception","payload":{"class":"E"}}"#)));
        assert!(!is_failure(&ev(r#"{"kind":"agent.tool_result","payload":{"error":"exit 1"},"meta":{"level":"error"},"origin":{"lang":"agent"}}"#)));
        assert!(!is_failure(&ev(r#"{"kind":"core.update","payload":{},"meta":{"level":"error"}}"#)));
        assert!(!is_failure(&ev(r#"{"kind":"core.log","payload":{"message":"x"},"meta":{"level":"warn"}}"#)));
    }

    #[test]
    fn same_problem_same_signature() {
        let a = ev(r#"{"kind":"core.exception","payload":{"class":"KeyError","message":"'sku'"},"origin":{"file":"/s/app.py","line":42,"fn":"total"}}"#);
        let b = ev(r#"{"kind":"core.exception","payload":{"class":"KeyError","message":"'qty'"},"origin":{"file":"/s/app.py","line":43,"fn":"total"}}"#);
        let c = ev(r#"{"kind":"core.exception","payload":{"class":"ValueError","message":"'sku'"},"origin":{"file":"/s/app.py","line":42,"fn":"total"}}"#);
        assert_eq!(signature(&a), signature(&b));
        assert_ne!(signature(&a), signature(&c));
        assert_eq!(title(&a), "KeyError: 'sku'");
        let l1 = ev(r#"{"kind":"core.log","payload":{"message":"Cart 771 not found for 'bob'"},"meta":{"level":"error"},"origin":{"file":"/s/Cart.php","line":88}}"#);
        let l2 = ev(r#"{"kind":"core.log","payload":{"message":"Cart 9 not found for 'ann'"},"meta":{"level":"error"},"origin":{"file":"/s/Cart.php","line":88}}"#);
        let l3 = ev(r#"{"kind":"core.log","payload":{"message":"Cart 9 not found for 'ann'"},"meta":{"level":"error"},"origin":{"file":"/s/Order.php","line":1}}"#);
        assert_eq!(signature(&l1), signature(&l2));
        assert_ne!(signature(&l1), signature(&l3));
        assert_eq!(template("Table 'wp.wp_x1' doesn't exist (id 0xdeadbeef42, 17 rows)"), "Table ? doesn't exist (id #, # rows)");
    }

    #[test]
    fn inline_code_markers() {
        for f in ["<stdin>", "/Users/me/shop/<stdin>", "/repo/<string>", "[eval]", "[eval]-wrapper", "C:\\code\\[stdin]", "Command line code", "Standard input code", "-", "<ipython-input-3-abc>"] {
            assert!(is_inline_code(f), "{f}");
        }
        for f in ["/Users/me/shop/app.py", "stdin.py", "/srv/eval.js", "node:internal/x", "<frozen runpy>"] {
            assert!(!is_inline_code(f), "{f}");
        }
    }

    #[test]
    fn system_paths_and_crashes() {
        let brew = "/opt/homebrew/Cellar/python@3.14/3.14.6/Frameworks/Python.framework/Versions/3.14/lib/python3.14/urllib/request.py";
        for p in [brew, "/usr/lib/python3/dist-packages/apt.py", "/System/Library/x.py", "/Users/me/.pyenv/versions/3.12.1/lib/python3.12/json/decoder.py", "C:\\Windows\\system32\\x.ps1"] {
            assert!(is_system_path(p), "{p}");
        }
        for p in ["/Users/me/src/shop/app.py", "/Users/me/Library/Application Support/x/y.py", "/srv/www/index.php", "/tmp/scratch/load.py"] {
            assert!(!is_system_path(p), "{p}");
        }
        let frames = |fs: &[&str]| serde_json::json!({ "frames": fs.iter().map(|f| serde_json::json!({ "file": f })).collect::<Vec<_>>() });
        assert!(is_system_crash("core.exception", &frames(&[brew, "/opt/homebrew/Library/Homebrew/brew.py"]), None));
        assert!(!is_system_crash("core.exception", &frames(&[brew, "/tmp/scratch/<string>"]), None));
        assert!(!is_system_crash("core.exception", &frames(&["node:internal/modules/esm/resolve", "node:net"]), None), "a missing module is the user's");
        assert!(is_system_crash("core.exception", &frames(&["node:internal/x", "/opt/homebrew/lib/node_modules/npm/lib/cli.js"]), None));
        assert!(is_runtime_internal("node:internal/modules/cjs/loader") && !is_system_path("node:internal/modules/cjs/loader"));
        assert!(!is_system_crash("core.log", &frames(&[brew]), None));
        assert!(is_system_crash("core.exception", &serde_json::json!({}), Some(brew)));
        assert!(!is_system_crash("core.exception", &serde_json::json!({}), None));
    }

    fn run(project: &str, f: impl FnOnce(&mut RunSummary)) -> RunSummary {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let mut r = RunSummary { run: format!("r{}", N.fetch_add(1, Ordering::Relaxed)), project: project.into(), last: "2026-11-28T10:00:00Z".into(), ..RunSummary::default() };
        f(&mut r);
        r
    }

    #[test]
    fn runs_say_what_they_are() {
        assert_eq!(run_kind(&run("p", |r| r.agent = true)), "agent");
        assert_eq!(run_kind(&run("p", |r| r.runtime = Some("browser".into()))), "browser");
        assert_eq!(run_kind(&run("p", |r| r.name = Some("GET /cart/{id} → 500 · CartController@show".into()))), "request");
        assert_eq!(run_kind(&run("p", |r| r.head = Some("GET /wp-admin/post.php?post=5".into()))), "request");
        assert_eq!(run_kind(&run("p", |r| r.name = Some("Laravel job".into()))), "job");
        assert_eq!(run_kind(&run("p", |r| r.file = Some("/s/tests/test_cart.py".into()))), "script");
        assert_eq!(run_kind(&run("p", |r| r.name = Some("pytest: 2 failed, 41 passed in 3.2 s".into()))), "test");
        assert_eq!(run_kind(&run("p", |r| r.name = Some("node:test cart.test.mjs: 1 passed in 0.1 s".into()))), "test");
        assert_eq!(run_kind(&run("p", |r| r.name = Some("jest: no tests in 0.0 s".into()))), "test");
        assert_eq!(run_kind(&run("p", |r| r.name = Some("queue worker: 3 jobs".into()))), "job");
    }

    #[test]
    fn projects_are_repositories_named_folders_elsewhere_system_or_agent_only() {
        let runs = vec![
            run("shop", |r| r.cwd = Some("/src/shop".into())),
            run("shop", |r| {
                r.agent = true;
                r.cwd = Some("/src/shop".into());
            }),
            run("cardo", |r| {
                r.agent = true;
                r.cwd = Some("/src/cardo".into());
            }),
            run("site", |r| {
                r.runtime = Some("browser".into());
                r.file = Some("http://localhost/a.js".into());
            }),
            run("scratch", |r| {
                r.cwd = Some("/tmp/x/scratch".into());
                r.errors = 2;
            }),
            run("homebrew", |r| {
                r.cwd = Some("/src/shop".into());
                r.file = Some("/opt/homebrew/Cellar/python/x.py".into());
            }),
            run("blog", |r| {
                r.cwd = Some("/tmp/x/blog".into());
                r.host = Some("h".into());
                r.pid = Some(42);
                r.last = "2026-11-28T09:00:00Z".into();
            }),
            run("wp-admin", |r| {
                r.cwd = Some("/tmp/x/blog/wp-admin".into());
                r.host = Some("h".into());
                r.pid = Some(42);
                r.errors = 1;
                r.last = "2026-11-28T11:00:00Z".into();
            }),
            run("ui", |r| {
                r.cwd = Some("/tmp/x/blog/ui".into());
                r.host = Some("h".into());
                r.pid = Some(43);
            }),
        ];
        let mut repo_of = |d: &str| d.starts_with("/src/shop").then(|| "shop".to_owned());
        let problems = vec![("wp-admin".to_owned(), "a".to_owned()), ("blog".to_owned(), "a".to_owned()), ("scratch".into(), "b".into())];
        let prefs = HashMap::from([("scratch".to_owned(), ProjectPrefs { pinned: true, hidden: false, runner: None })]);
        let c = catalog(&runs, &problems, &prefs, &mut repo_of);
        let kind = |n: &str| c.get(n).map(|p| p.kind);
        assert_eq!(kind("shop"), Some("repo"));
        assert_eq!(kind("cardo"), Some("agent"));
        assert_eq!(kind("site"), Some("named"));
        assert_eq!(kind("scratch"), Some("elsewhere"));
        assert_eq!(kind("homebrew"), Some("system"));
        assert_eq!(kind("ui"), Some("elsewhere"), "another process: not part of the site");
        let blog = c.get("wp-admin").unwrap();
        assert_eq!((blog.project.as_str(), blog.runs, blog.failing, blog.problems), ("blog", 2, 1, 1));
        assert_eq!(blog.includes, ["wp-admin"]);
        assert_eq!(blog.last, "2026-11-28T11:00:00Z");
        assert_eq!(c.members("blog"), ["blog", "wp-admin"]);
        assert_eq!(c.get("shop").map(|p| (p.runs, p.sessions)), Some((1, 1)));
        assert!(c.get("scratch").unwrap().pinned);
    }
}
