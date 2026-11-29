//! Defaults Glint decides instead of asking (docs/design/smart-defaults.md): the editor files open
//! in, the test runner a regression test is written for, the Agents view's window, the language
//! of code examples.
//!
//! Every decision is a [`Decided`] that says which tier decided it, in this order:
//! the user's explicit choice > evidence Glint recorded > the project's files > the machine
//! (environment) > a global default. The deciders are pure functions over evidence; the probes
//! that gather it read this machine only (read only, nothing leaves it) and the store.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use glint_core::{Hub, Query};

/// Which tier decided a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The user picked it (a setting, a per-project choice).
    Choice,
    /// Glint saw it happen: a test runner that ran, the app an agent ran in.
    Recorded,
    /// The project's own files.
    Project,
    /// The language of the project's events.
    Language,
    /// This machine: running apps, recently used apps, environment variables.
    Environment,
    /// Nothing better: the global default.
    Default,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// A decided value, with where it came from and why, in words the window can show.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Decided {
    pub value: String,
    pub source: Source,
    pub confidence: Confidence,
    pub why: String,
    /// Other values the evidence also named (a conflict that was resolved).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
}

impl Decided {
    fn new(value: &str, source: Source, confidence: Confidence, why: impl Into<String>) -> Self {
        Decided { value: value.to_owned(), source, confidence, why: why.into(), also: Vec::new() }
    }
}

// ------------------------------------------------------------------ test runners

/// Runners a regression test can be written for.
pub const RUNNERS: &[&str] = &["pytest", "jest", "vitest", "node", "mocha", "phpunit", "laravel"];

/// What a runner is called in the window.
pub fn runner_label(r: &str) -> &str {
    match r {
        "jest" => "Jest",
        "vitest" => "Vitest",
        "node" => "node:test",
        "mocha" => "Mocha",
        "phpunit" => "PHPUnit",
        "laravel" => "PHPUnit (Laravel)",
        other => other,
    }
}

/// The language a runner's tests are written in: `python`, `js` or `php`.
pub fn runner_lang(r: &str) -> &'static str {
    match r {
        "jest" | "vitest" | "node" | "mocha" => "js",
        "phpunit" | "laravel" => "php",
        _ => "python",
    }
}

/// A language's own runner when nothing else is known.
pub fn lang_default(lang: &str, root: Option<&Path>) -> &'static str {
    match lang {
        "php" if root.is_some_and(|r| r.join("artisan").is_file()) => "laravel",
        "php" => "phpunit",
        "js" => "jest",
        _ => "pytest",
    }
}

/// Normalises a language name from events or files to `python`, `js` or `php`.
pub fn norm_lang(l: &str) -> Option<&'static str> {
    match l.to_ascii_lowercase().as_str() {
        "python" | "py" => Some("python"),
        "php" => Some("php"),
        "js" | "node" | "javascript" | "typescript" | "ts" | "browser" | "deno" | "bun" => Some("js"),
        _ => None,
    }
}

/// What Glint recorded about a project's tests, newest first.
#[derive(Debug, Clone, Default)]
pub struct RunnerEvidence {
    /// `payload.test.runner` of recorded test runs (`pytest`, `node:test`, …), one per run.
    pub runners: Vec<String>,
    /// Test commands that passed (`npx vitest run`, `php artisan test`, `npm test`).
    pub commands: Vec<String>,
}

impl RunnerEvidence {
    /// Reads the project's newest test events and passed test commands from the store.
    pub async fn gather(hub: &Hub, project: &str) -> Self {
        let mut found: Vec<(DateTime<Utc>, String, String)> = Vec::new();
        for kind in ["core.measure", "core.exception"] {
            let q = Query { project: Some(project.to_owned()), kind: Some(kind.into()), limit: Some(300), ..Query::default() };
            if let Ok(list) = hub.query(q).await {
                found.extend(list.iter().filter_map(|e| Some((e.ts, e.run.clone(), e.payload.get("test")?.get("runner")?.as_str()?.to_owned()))));
            }
        }
        found.sort_by_key(|x| std::cmp::Reverse(x.0));
        // One per test run: a run with ten failing tests is one piece of evidence.
        let mut seen = std::collections::HashSet::new();
        found.retain(|(_, run, r)| seen.insert((run.clone(), r.clone())));
        let f = glint_core::TestRunFilter { projects: Vec::new(), id: None, run: None, limit: 20 };
        let commands = hub.test_runs(Some(project.to_owned()), f).await.map(|l| l.into_iter().map(|t| t.command).collect()).unwrap_or_default();
        RunnerEvidence { runners: found.into_iter().map(|(_, _, r)| r).collect(), commands }
    }
}

/// A runner Glint's hooks or `glint run` named, as a runner it can write for.
fn from_recorded(name: &str, root: Option<&Path>) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "pytest" | "unittest" | "django" => "pytest",
        "jest" => "jest",
        "vitest" => "vitest",
        "node:test" | "node" | "nodetest" => "node",
        "mocha" => "mocha",
        "laravel" => "laravel",
        "phpunit" | "pest" => lang_default("php", root),
        _ => return None,
    })
}

/// The runner a shell command runs, if it says; `npm test` and friends through `scripts.test`.
fn from_command(cmd: &str, root: Option<&Path>, pkg: Option<&Value>) -> Option<&'static str> {
    let c = cmd.to_ascii_lowercase();
    let has = |w: &str| c.split(|ch: char| ch.is_whitespace() || ch == '/' || ch == '"' || ch == '\'').any(|t| t == w);
    if has("artisan") && has("test") {
        return Some("laravel");
    }
    if has("vitest") {
        return Some("vitest");
    }
    if has("jest") {
        return Some("jest");
    }
    if has("mocha") {
        return Some("mocha");
    }
    if c.contains("node --test") {
        return Some("node");
    }
    if has("pytest") || c.contains("-m unittest") || c.contains("manage.py test") {
        return Some("pytest");
    }
    if has("phpunit") || has("pest") {
        return Some(lang_default("php", root));
    }
    let npm = ["npm test", "npm run test", "npm t", "yarn test", "pnpm test", "pnpm run test", "bun run test", "yarn run test"];
    if npm.iter().any(|n| c.trim_start().starts_with(n)) {
        let script = pkg?.get("scripts")?.get("test")?.as_str()?;
        return from_command(script, root, None);
    }
    None
}

/// Reads a small text file: at most 256 KB, else nothing.
fn read_small(p: &Path) -> Option<String> {
    let meta = std::fs::metadata(p).ok()?;
    (meta.is_file() && meta.len() <= 256 * 1024).then(|| std::fs::read_to_string(p).ok()).flatten()
}

fn any_file(root: &Path, names: &[&str]) -> Option<String> {
    names.iter().find(|n| root.join(n).is_file()).map(|n| (*n).to_owned())
}

fn json_has(v: Option<&Value>, sections: &[&str], key: &str) -> bool {
    v.is_some_and(|v| sections.iter().any(|s| v.get(*s).and_then(|d| d.get(key)).is_some()))
}

/// The runners a checkout's files point at, best first: PHP, then Python, then JavaScript.
pub fn project_runners(root: &Path) -> Vec<Decided> {
    let mut out: Vec<Decided> = Vec::new();
    let push = |out: &mut Vec<Decided>, d: Decided| {
        if !out.iter().any(|x| x.value == d.value) {
            out.push(d);
        }
    };
    // PHP: Laravel's artisan, else PHPUnit or Pest from composer.json or phpunit.xml.
    let composer: Option<Value> = read_small(&root.join("composer.json")).and_then(|t| serde_json::from_str(&t).ok());
    let php_tests = json_has(composer.as_ref(), &["require-dev", "require"], "phpunit/phpunit") || json_has(composer.as_ref(), &["require-dev", "require"], "pestphp/pest");
    let phpunit_xml = any_file(root, &["phpunit.xml", "phpunit.xml.dist", "phpunit.dist.xml"]);
    if root.join("artisan").is_file() {
        push(&mut out, Decided::new("laravel", Source::Project, Confidence::High, "the project is a Laravel app (artisan)"));
    } else if let Some(f) = &phpunit_xml {
        push(&mut out, Decided::new("phpunit", Source::Project, Confidence::High, format!("{f} is in the project")));
    } else if php_tests {
        push(&mut out, Decided::new("phpunit", Source::Project, Confidence::High, "PHPUnit is in composer.json"));
    } else if composer.is_some() {
        push(&mut out, Decided::new("phpunit", Source::Project, Confidence::Medium, "the project is PHP (composer.json)"));
    }
    // Python: pytest's own files and sections, else any Python project (pytest runs unittest too).
    let pyproject = read_small(&root.join("pyproject.toml")).unwrap_or_default();
    let setup_cfg = read_small(&root.join("setup.cfg")).unwrap_or_default();
    let tox = read_small(&root.join("tox.ini")).unwrap_or_default();
    let reqs = ["requirements.txt", "requirements-dev.txt", "requirements_dev.txt", "requirements/dev.txt", "requirements-test.txt"].iter().filter_map(|f| read_small(&root.join(f))).collect::<Vec<_>>().join("\n");
    let pytest_why = if let Some(f) = any_file(root, &["pytest.ini", "conftest.py"]) {
        Some(format!("{f} is in the project"))
    } else if pyproject.contains("[tool.pytest") {
        Some("pyproject.toml configures pytest".into())
    } else if tox.contains("[pytest]") || setup_cfg.contains("[tool:pytest]") {
        Some(format!("{} configures pytest", if tox.contains("[pytest]") { "tox.ini" } else { "setup.cfg" }))
    } else if pyproject.contains("\"pytest") || pyproject.contains("pytest =") || reqs.lines().any(|l| l.trim_start().to_ascii_lowercase().starts_with("pytest")) {
        Some("pytest is a dependency".into())
    } else {
        None
    };
    match pytest_why {
        Some(w) => push(&mut out, Decided::new("pytest", Source::Project, Confidence::High, w)),
        None if !pyproject.is_empty() || root.join("setup.py").is_file() || root.join("manage.py").is_file() || !reqs.is_empty() => {
            push(&mut out, Decided::new("pytest", Source::Project, Confidence::Medium, "the project is Python"));
        }
        None => {}
    }
    // JavaScript last: a backend app often has a package.json only to build its assets.
    // The test script decides, then config files, then dependencies.
    let pkg: Option<Value> = read_small(&root.join("package.json")).and_then(|t| serde_json::from_str(&t).ok());
    if let Some(p) = &pkg {
        let deps = ["devDependencies", "dependencies"];
        let script = p.get("scripts").and_then(|s| s.get("test")).and_then(Value::as_str).unwrap_or("");
        let by_script = from_command(script, Some(root), None).filter(|r| runner_lang(r) == "js");
        let configs: Vec<(&str, Option<String>)> = vec![
            ("vitest", any_file(root, &["vitest.config.ts", "vitest.config.js", "vitest.config.mts", "vitest.config.mjs", "vitest.config.cjs", "vitest.workspace.ts"])),
            ("jest", any_file(root, &["jest.config.js", "jest.config.ts", "jest.config.mjs", "jest.config.cjs", "jest.config.json"]).or_else(|| p.get("jest").map(|_| "\"jest\" in package.json".into()))),
            ("mocha", any_file(root, &[".mocharc.yml", ".mocharc.yaml", ".mocharc.json", ".mocharc.js", ".mocharc.cjs"])),
        ];
        let in_deps: Vec<&str> = ["vitest", "jest", "mocha"].into_iter().filter(|r| json_has(Some(p), &deps, r)).collect();
        let mut named: Vec<&str> = Vec::new();
        if let Some(r) = by_script {
            named.push(r);
            push(&mut out, Decided::new(r, Source::Project, Confidence::High, format!("package.json runs tests with `{}`", script.trim())));
        }
        for (r, f) in &configs {
            if let Some(f) = f {
                named.push(r);
                push(&mut out, Decided::new(r, Source::Project, Confidence::High, format!("{f} is in the project")));
            }
        }
        for r in &in_deps {
            named.push(r);
            push(&mut out, Decided::new(r, Source::Project, Confidence::High, format!("{r} is in package.json")));
        }
        named.dedup();
        let js: Vec<String> = out.iter().filter(|d| runner_lang(&d.value) == "js").map(|d| d.value.clone()).collect();
        if js.len() > 1 && by_script.is_none() {
            // Two runners and no test script to pick one: keep the order, but say so.
            if let Some(first) = out.iter_mut().find(|d| runner_lang(&d.value) == "js") {
                first.confidence = Confidence::Medium;
                first.also = js[1..].to_vec();
            }
        }
    }
    out
}

/// Every runner the evidence names for a project, best first: the user's choice, then runners
/// that ran (newest first), then the project's files, then the language of its events, then
/// pytest. `langs` are the project's event languages, most common first.
pub fn runners(root: Option<&Path>, ev: &RunnerEvidence, langs: &[String], choice: Option<&str>) -> Vec<Decided> {
    let mut out: Vec<Decided> = Vec::new();
    let mut push = |d: Decided| {
        if !out.iter().any(|x| x.value == d.value) {
            out.push(d);
        }
    };
    if let Some(c) = choice.filter(|c| RUNNERS.contains(c)) {
        push(Decided::new(c, Source::Choice, Confidence::High, "you chose it for this project"));
    }
    let pkg: Option<Value> = root.and_then(|r| read_small(&r.join("package.json"))).and_then(|t| serde_json::from_str(&t).ok());
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    let recorded: Vec<&'static str> = ev.runners.iter().filter_map(|r| from_recorded(r, root)).collect();
    for r in &recorded {
        *counts.entry(r).or_default() += 1;
    }
    for r in &recorded {
        let n = counts[r];
        push(Decided::new(r, Source::Recorded, Confidence::High, format!("{} ran this project's tests{}", runner_label(r), if n > 1 { format!(" (newest of {n} test runs)") } else { String::new() })));
    }
    for c in &ev.commands {
        if let Some(r) = from_command(c, root, pkg.as_ref()) {
            push(Decided::new(r, Source::Recorded, Confidence::High, format!("`{}` passed in this project", c.trim())));
        }
    }
    if let Some(r) = root {
        for d in project_runners(r) {
            push(d);
        }
    }
    for l in langs {
        if let Some(l) = norm_lang(l) {
            let r = lang_default(l, root);
            push(Decided::new(r, Source::Language, Confidence::Low, format!("the project's events are {}", match l {
                "js" => "JavaScript",
                "php" => "PHP",
                _ => "Python",
            })));
        }
    }
    push(Decided::new("pytest", Source::Default, Confidence::Low, "nothing in the project names a runner"));
    // A resolved conflict: name the other runners of the winner's language.
    let first_lang = runner_lang(&out[0].value);
    let others: Vec<String> = out[1..].iter().filter(|d| runner_lang(&d.value) == first_lang && d.source != Source::Default && d.source != Source::Language).map(|d| d.value.clone()).collect();
    for o in others {
        if !out[0].also.contains(&o) {
            out[0].also.push(o);
        }
    }
    out
}

/// The runner for a test in `lang` (the failing code's or the server's language): the first
/// candidate in that language, else that language's own runner. Without a language, the first.
pub fn runner_for(cands: &[Decided], lang: Option<&str>, root: Option<&Path>) -> Decided {
    let Some(lang) = lang.and_then(norm_lang) else { return cands.first().cloned().unwrap_or_else(|| Decided::new("pytest", Source::Default, Confidence::Low, "nothing names a runner")) };
    cands.iter().find(|d| runner_lang(&d.value) == lang && d.source != Source::Default).cloned().unwrap_or_else(|| {
        let r = lang_default(lang, root);
        Decided::new(r, Source::Language, Confidence::Low, format!("the failing code is {}", match lang {
            "js" => "JavaScript",
            "php" => "PHP",
            _ => "Python",
        }))
    })
}

// ------------------------------------------------------------------ editors

/// Editors Glint can open a file in: id, macOS app name, command on PATH.
pub const EDITORS: &[(&str, &str, &str)] = &[
    ("vscode", "Visual Studio Code", "code"),
    ("cursor", "Cursor", "cursor"),
    ("phpstorm", "PhpStorm", "phpstorm"),
    ("zed", "Zed", "zed"),
    ("windsurf", "Windsurf", "windsurf"),
    ("webstorm", "WebStorm", "webstorm"),
    ("pycharm", "PyCharm", "pycharm"),
    ("idea", "IntelliJ IDEA", "idea"),
    ("sublime", "Sublime Text", "subl"),
];

fn editor_name(id: &str) -> &str {
    match id {
        "vscode" => "VS Code",
        other => EDITORS.iter().find(|e| e.0 == other).map_or(other, |e| e.1),
    }
}

/// The app a coding agent ran in, from its environment (`glint hook` records it at session start).
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, Serialize)]
pub struct Host {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term_program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_emulator: Option<String>,
}

impl Host {
    /// This process's own environment: what `glint hook` sends.
    pub fn from_env() -> Option<Self> {
        let v = |k: &str| std::env::var(k).ok().filter(|s| !s.is_empty() && s.len() < 200);
        let h = Host { bundle_id: v("__CFBundleIdentifier"), term_program: v("TERM_PROGRAM"), terminal_emulator: v("TERMINAL_EMULATOR") };
        (h != Host::default()).then_some(h)
    }

    /// The editor this host is, if it is one (not a terminal or the Claude app).
    pub fn editor(&self) -> Option<&'static str> {
        let by_bundle = self.bundle_id.as_deref().and_then(|b| {
            Some(match b {
                "com.microsoft.VSCode" | "com.microsoft.VSCodeInsiders" | "com.vscodium" => "vscode",
                "com.todesktop.230313mzl4w4u92" => "cursor",
                "com.exafunction.windsurf" | "com.codeium.windsurf" => "windsurf",
                "dev.zed.Zed" | "dev.zed.Zed-Preview" => "zed",
                "com.jetbrains.PhpStorm" => "phpstorm",
                "com.jetbrains.pycharm" | "com.jetbrains.pycharm.ce" => "pycharm",
                "com.jetbrains.WebStorm" => "webstorm",
                "com.jetbrains.intellij" | "com.jetbrains.intellij.ce" => "idea",
                "com.sublimetext.4" | "com.sublimetext.3" => "sublime",
                _ => return None,
            })
        });
        by_bundle.or(match self.term_program.as_deref() {
            Some("vscode") => Some("vscode"),
            Some("zed") => Some("zed"),
            _ => None,
        })
    }
}

/// The newest agent hosts recorded for a project (`payload.host` of its agent sessions).
pub async fn hosts(hub: &Hub, project: &str) -> Vec<(DateTime<Utc>, Host)> {
    let q = Query { project: Some(project.to_owned()), kind: Some("agent.session".into()), limit: Some(50), ..Query::default() };
    let mut out: Vec<(DateTime<Utc>, Host)> = hub.query(q).await.unwrap_or_default().into_iter().filter_map(|e| Some((e.ts, serde_json::from_value(e.payload.get("host")?.clone()).ok()?))).collect();
    out.sort_by_key(|x| std::cmp::Reverse(x.0));
    out
}

/// What this machine says about editors.
#[derive(Debug, Clone, Default)]
pub struct EditorEnv {
    /// Installed editors, in [`EDITORS`] order.
    pub installed: Vec<String>,
    /// Editors running now.
    pub running: Vec<String>,
    /// When each editor last saved its own state: when it was last used.
    pub last_used: Vec<(String, SystemTime)>,
    /// Folders an editor opened, with when: VS Code family workspace records, JetBrains recents.
    pub workspaces: Vec<(String, PathBuf, SystemTime)>,
    /// `$VISUAL` / `$EDITOR`, as an editor id.
    pub visual: Option<String>,
}

fn ago(t: SystemTime) -> String {
    let s = SystemTime::now().duration_since(t).unwrap_or_default().as_secs();
    match s {
        0..=119 => "just now".into(),
        120..=7199 => format!("{} min ago", s / 60),
        7200..=172_799 => format!("{} hours ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

/// Which editor opens this project's files. `root` is its checkout on this machine.
pub fn editor(root: Option<&Path>, choice: Option<&str>, hosts: &[Host], env: &EditorEnv) -> Decided {
    if let Some(c) = choice.filter(|c| !c.is_empty()) {
        return Decided::new(c, Source::Choice, Confidence::High, "your choice");
    }
    let installed = |id: &str| env.installed.iter().any(|x| x == id);
    let last = |id: &str| env.last_used.iter().filter(|(e, _)| e == id).map(|(_, t)| *t).max();
    // 1. The app the coding agent ran in for this project.
    if let Some((h, id)) = hosts.iter().find_map(|h| h.editor().map(|id| (h, id))) {
        let _ = h;
        return Decided::new(id, Source::Recorded, Confidence::High, format!("your coding agent runs in {}", editor_name(id)));
    }
    if let Some(root) = root {
        // 2. An editor that has this folder open (or opened it), the most recent first.
        let mut ws: Vec<&(String, PathBuf, SystemTime)> = env.workspaces.iter().filter(|(e, p, _)| p == root && installed(e)).collect();
        ws.sort_by_key(|x| std::cmp::Reverse(x.2));
        if let Some((id, _, t)) = ws.first() {
            let mut d = Decided::new(id, Source::Project, Confidence::High, format!("{} opened this folder {}", editor_name(id), ago(*t)));
            d.also = ws[1..].iter().map(|w| w.0.clone()).filter(|e| e != id).collect();
            d.also.dedup();
            return d;
        }
        // 3. Project markers, for editors that are installed.
        let lang_ide = || {
            if root.join("composer.json").is_file() {
                "phpstorm"
            } else if root.join("pyproject.toml").is_file() || root.join("setup.py").is_file() || root.join("requirements.txt").is_file() {
                "pycharm"
            } else if root.join("package.json").is_file() {
                "webstorm"
            } else {
                "idea"
            }
        };
        let jetbrains = || {
            let want = lang_ide();
            if installed(want) { Some(want) } else { ["phpstorm", "pycharm", "webstorm", "idea"].into_iter().find(|i| installed(i)) }
        };
        let markers: Vec<(&str, Option<&str>)> = vec![
            (".cursor", installed("cursor").then_some("cursor")),
            (".cursorrules", installed("cursor").then_some("cursor")),
            (".zed", installed("zed").then_some("zed")),
            (".idea", jetbrains()),
            (".vscode", if installed("vscode") { Some("vscode") } else if installed("cursor") { Some("cursor") } else if installed("windsurf") { Some("windsurf") } else { None }),
        ];
        let hits: Vec<(&str, &str)> = markers.into_iter().filter_map(|(m, id)| id.filter(|_| root.join(m).exists()).map(|id| (m, id))).collect();
        if !hits.is_empty() {
            // Several markers: the most recently used of their editors.
            let best = hits.iter().max_by_key(|(_, id)| last(id)).copied().unwrap_or(hits[0]);
            let mut d = Decided::new(best.1, Source::Project, Confidence::Medium, format!("the project has {}", best.0));
            d.also = hits.iter().map(|h| h.1.to_owned()).filter(|e| e != best.1).collect();
            d.also.dedup();
            return d;
        }
    }
    // 4. The machine: an editor running now, the most recently used, $VISUAL.
    let by_recency = |list: &[String]| list.iter().max_by_key(|id| last(id)).cloned();
    let running: Vec<String> = env.running.iter().filter(|e| installed(e)).cloned().collect();
    if let Some(id) = by_recency(&running) {
        let mut d = Decided::new(&id, Source::Environment, Confidence::Medium, format!("{} is running", editor_name(&id)));
        d.also = running.iter().filter(|e| **e != id).cloned().collect();
        return d;
    }
    if let Some((id, t)) = env.installed.iter().filter_map(|id| last(id).map(|t| (id, t))).max_by_key(|x| x.1) {
        let mut d = Decided::new(id, Source::Environment, Confidence::Medium, format!("used most recently ({})", ago(t)));
        d.also = env.installed.iter().filter(|e| *e != id).cloned().collect();
        return d;
    }
    if let Some(v) = env.visual.as_deref().filter(|v| installed(v) || env.installed.is_empty()) {
        return Decided::new(v, Source::Environment, Confidence::Low, "$VISUAL or $EDITOR names it");
    }
    match env.installed.first() {
        Some(id) => {
            let mut d = Decided::new(id, Source::Default, Confidence::Low, "the only editor found here");
            if env.installed.len() > 1 {
                d.why = "the first editor found here".into();
                d.also = env.installed[1..].to_vec();
            }
            d
        }
        None => Decided::new("vscode", Source::Default, Confidence::Low, "no editor found here"),
    }
}

/// An editor id for a `$VISUAL` / `$EDITOR` value such as `code --wait` or `/usr/local/bin/subl -w`.
fn editor_from_command(cmd: &str) -> Option<String> {
    let first = cmd.split_whitespace().next()?;
    let bin = Path::new(first).file_name()?.to_str()?;
    Some(match bin {
        "code" | "code-insiders" | "codium" => "vscode",
        "cursor" => "cursor",
        "zed" => "zed",
        "subl" => "sublime",
        "windsurf" => "windsurf",
        "idea" => "idea",
        "pstorm" | "phpstorm" => "phpstorm",
        "pycharm" | "charm" => "pycharm",
        "webstorm" | "wstorm" => "webstorm",
        _ => return None,
    }
    .to_owned())
}

fn app_support(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") { home.join("Library/Application Support") } else { home.join(".config") }
}

/// `file:///Users/me/my%20shop` → `/Users/me/my shop`.
fn file_url_path(u: &str) -> Option<PathBuf> {
    let rest = u.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&rest[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8(out).ok()?))
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Reads what this machine says about editors, under `home`. Read only; folder paths are kept
/// in memory to compare with a project's checkout and never stored or sent.
pub fn probe_env_at(home: &Path, apps: &[PathBuf], path_dirs: &[PathBuf], ps: Option<&str>) -> EditorEnv {
    let support = app_support(home);
    let installed: Vec<String> = EDITORS
        .iter()
        .filter(|(_, app, cmd)| apps.iter().any(|d| d.join(format!("{app}.app")).exists()) || path_dirs.iter().any(|d| d.join(cmd).is_file()))
        .map(|(id, _, _)| (*id).to_owned())
        .collect();
    let running: Vec<String> = ps
        .map(|ps| EDITORS.iter().filter(|(_, app, _)| ps.lines().any(|l| l.contains(&format!("/{app}.app/Contents/MacOS/")))).map(|(id, _, _)| (*id).to_owned()).collect())
        .unwrap_or_default();
    let mut last_used = Vec::new();
    let mut workspaces = Vec::new();
    for (id, dir) in [("vscode", "Code"), ("cursor", "Cursor"), ("windsurf", "Windsurf")] {
        let user = support.join(dir).join("User");
        if let Some(t) = mtime(&user.join("globalStorage/state.vscdb")) {
            last_used.push((id.to_owned(), t));
        }
        let Ok(rd) = std::fs::read_dir(user.join("workspaceStorage")) else { continue };
        for d in rd.flatten().take(2000) {
            let Some(text) = read_small(&d.path().join("workspace.json")) else { continue };
            let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
            if let (Some(p), Some(t)) = (v.get("folder").and_then(Value::as_str).and_then(file_url_path), mtime(&d.path())) {
                workspaces.push((id.to_owned(), p, t));
            }
        }
    }
    for (id, p) in [("zed", support.join("Zed/db")), ("sublime", support.join("Sublime Text/Local/Session.sublime_session"))] {
        if let Some(t) = mtime(&p) {
            last_used.push((id.to_owned(), t));
        }
    }
    // JetBrains: <support>/JetBrains/<Product><version>/options/recentProjects.xml.
    if let Ok(rd) = std::fs::read_dir(support.join("JetBrains")) {
        for d in rd.flatten() {
            let name = d.file_name().to_string_lossy().to_ascii_lowercase();
            let id = if name.starts_with("phpstorm") {
                "phpstorm"
            } else if name.starts_with("pycharm") {
                "pycharm"
            } else if name.starts_with("webstorm") {
                "webstorm"
            } else if name.starts_with("intellijidea") || name.starts_with("ideaic") {
                "idea"
            } else {
                continue;
            };
            let recent = d.path().join("options/recentProjects.xml");
            let Some(t) = mtime(&recent).or_else(|| mtime(&d.path().join("options"))) else { continue };
            last_used.push((id.to_owned(), t));
            let Some(xml) = read_small(&recent) else { continue };
            for part in xml.split("<entry key=\"").skip(1) {
                let Some(p) = part.split('"').next() else { continue };
                let p = p.replace("$USER_HOME$", &home.to_string_lossy());
                workspaces.push((id.to_owned(), PathBuf::from(p), t));
            }
        }
    }
    let visual = ["VISUAL", "EDITOR"].iter().find_map(|k| std::env::var(k).ok().and_then(|v| editor_from_command(&v)));
    EditorEnv { installed, running, last_used, workspaces, visual }
}

static ENV_CACHE: std::sync::Mutex<Option<(Instant, EditorEnv)>> = std::sync::Mutex::new(None);

/// [`probe_env_at`] for this machine, cached for a minute.
pub fn probe_env() -> EditorEnv {
    let mut c = ENV_CACHE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((at, env)) = c.as_ref()
        && at.elapsed() < Duration::from_secs(60)
    {
        return env.clone();
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let apps = [PathBuf::from("/Applications"), home.join("Applications")];
    let path_dirs: Vec<PathBuf> = if cfg!(target_os = "macos") { Vec::new() } else { std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default() };
    let ps = std::process::Command::new("ps").args(["-axo", "comm="]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let env = probe_env_at(&home, &apps, &path_dirs, ps.as_deref());
    *c = Some((Instant::now(), env.clone()));
    env
}

/// The git checkout (or the nearest folder with a project file) that holds `file`.
pub fn checkout_of(file: &Path) -> Option<PathBuf> {
    let mut dir = if file.is_dir() { Some(file) } else { file.parent() };
    let mut fallback = None;
    while let Some(d) = dir {
        if d.join(".git").exists() {
            return Some(d.to_path_buf());
        }
        if fallback.is_none() && ["package.json", "pyproject.toml", "composer.json", "setup.py", "artisan"].iter().any(|f| d.join(f).exists()) {
            fallback = Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    fallback
}

// ------------------------------------------------------------------ Agents view, docs language

/// The Agents view's window in days: the shortest of 1, 7 and 30 that holds at least three
/// agent sessions, else the shortest that holds any, else 7. `sessions` are their last activity.
pub fn agents_window(sessions: &[DateTime<Utc>], now: DateTime<Utc>) -> Decided {
    let within = |d: i64| sessions.iter().filter(|t| now - **t <= chrono::Duration::days(d)).count();
    let windows = [(1, "the last 24 hours"), (7, "the last 7 days"), (30, "the last 30 days")];
    for (d, name) in windows {
        let n = within(d);
        if n >= 3 {
            return Decided::new(&d.to_string(), Source::Recorded, Confidence::High, format!("{n} agent sessions in {name}"));
        }
    }
    for (d, name) in windows {
        let n = within(d);
        if n > 0 {
            return Decided::new(&d.to_string(), Source::Recorded, Confidence::Medium, format!("{} in {name}", if n == 1 { "1 agent session".into() } else { format!("{n} agent sessions") }));
        }
    }
    Decided::new("7", Source::Default, Confidence::Low, "no agent sessions in 30 days")
}

/// The docs tab for a set of event languages (most common first): `php`, `python`, `node`, `browser`.
pub fn language(langs: &[String]) -> Option<Decided> {
    let l = langs.first()?;
    let tab = match l.to_ascii_lowercase().as_str() {
        "php" => "php",
        "python" | "py" => "python",
        "browser" => "browser",
        "js" | "node" | "javascript" | "typescript" | "ts" | "deno" | "bun" => "node",
        _ => return None,
    };
    let name = match tab {
        "php" => "PHP",
        "python" => "Python",
        "browser" => "from a browser",
        _ => "JavaScript",
    };
    Some(Decided::new(tab, Source::Recorded, Confidence::Medium, format!("most events here are {name}")))
}

/// The languages of a project's recent events (or every project's), most common first; coding
/// agents' own events and unknown languages left out.
pub async fn event_langs(hub: &Hub, project: Option<&str>) -> Vec<String> {
    let q = Query { project: project.map(str::to_owned), limit: Some(500), ..Query::default() };
    let mut counts: HashMap<String, usize> = HashMap::new();
    for e in hub.query(q).await.unwrap_or_default() {
        if let Some(l) = e.origin.lang.as_deref().filter(|l| !l.is_empty() && *l != "agent") {
            *counts.entry(l.to_ascii_lowercase()).or_default() += 1;
        }
    }
    let mut v: Vec<(String, usize)> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.into_iter().map(|(l, _)| l).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("glint-detect-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn commands_name_runners() {
        let pkg: Value = serde_json::json!({"scripts": {"test": "node --test"}});
        assert_eq!(from_command("npx vitest run", None, None), Some("vitest"));
        assert_eq!(from_command("python -m pytest -q tests/", None, None), Some("pytest"));
        assert_eq!(from_command("php artisan test --filter Cart", None, None), Some("laravel"));
        assert_eq!(from_command("./vendor/bin/phpunit", None, None), Some("phpunit"));
        assert_eq!(from_command("npm test", None, Some(&pkg)), Some("node"));
        assert_eq!(from_command("ls -la", None, None), None);
        assert_eq!(from_command("cargo test", None, None), None);
    }

    #[test]
    fn recorded_runner_beats_project_files_and_a_choice_beats_both() {
        let d = tmp("rec");
        std::fs::write(d.join("package.json"), r#"{"devDependencies": {"jest": "1"}}"#).unwrap();
        let ev = RunnerEvidence { runners: vec!["vitest".into(), "vitest".into()], commands: vec![] };
        let c = runners(Some(&d), &ev, &[], None);
        assert_eq!((c[0].value.as_str(), c[0].source), ("vitest", Source::Recorded));
        assert_eq!(c[0].also, vec!["jest".to_owned()]);
        assert_eq!(runners(Some(&d), &ev, &[], Some("mocha"))[0].source, Source::Choice);
        // A runner name Glint cannot write for is not evidence.
        let ev = RunnerEvidence { runners: vec!["cargo".into()], commands: vec![] };
        assert_eq!(runners(Some(&d), &ev, &[], None)[0].value, "jest");
    }

    #[test]
    fn language_then_default_without_files() {
        let c = runners(None, &RunnerEvidence::default(), &["php".into()], None);
        assert_eq!((c[0].value.as_str(), c[0].source), ("phpunit", Source::Language));
        let c = runners(None, &RunnerEvidence::default(), &[], None);
        assert_eq!((c[0].value.as_str(), c[0].source), ("pytest", Source::Default));
    }

    #[test]
    fn runner_for_follows_the_failures_language() {
        let d = tmp("poly");
        std::fs::write(d.join("artisan"), "").unwrap();
        std::fs::write(d.join("package.json"), r#"{"scripts": {"test": "vitest run"}, "devDependencies": {"vitest": "3"}}"#).unwrap();
        let c = runners(Some(&d), &RunnerEvidence::default(), &[], None);
        assert_eq!(runner_for(&c, Some("php"), Some(&d)).value, "laravel");
        assert_eq!(runner_for(&c, Some("node"), Some(&d)).value, "vitest");
        assert_eq!(runner_for(&c, Some("python"), Some(&d)).value, "pytest");
        assert_eq!(runner_for(&c, None, Some(&d)).value, "laravel");
    }

    #[test]
    fn agent_host_names_the_editor_and_a_terminal_does_not() {
        let cursor = Host { bundle_id: Some("com.todesktop.230313mzl4w4u92".into()), term_program: Some("vscode".into()), terminal_emulator: None };
        assert_eq!(cursor.editor(), Some("cursor"));
        let iterm = Host { bundle_id: Some("com.googlecode.iterm2".into()), term_program: Some("iTerm.app".into()), terminal_emulator: None };
        assert_eq!(iterm.editor(), None);
        let claude = Host { bundle_id: Some("com.anthropic.claudefordesktop".into()), ..Host::default() };
        assert_eq!(claude.editor(), None);
        let env = EditorEnv { installed: vec!["vscode".into(), "cursor".into()], ..EditorEnv::default() };
        let d = editor(None, None, &[iterm, cursor], &env);
        assert_eq!((d.value.as_str(), d.source), ("cursor", Source::Recorded));
        assert_eq!(editor(None, Some("zed"), &[], &env).source, Source::Choice);
    }

    #[test]
    fn editor_from_workspaces_markers_and_recency() {
        let d = tmp("ed");
        let old = SystemTime::now() - Duration::from_secs(86400 * 90);
        let new = SystemTime::now() - Duration::from_secs(3600);
        let mut env = EditorEnv { installed: vec!["vscode".into(), "cursor".into(), "phpstorm".into()], last_used: vec![("cursor".into(), old), ("vscode".into(), new)], ..EditorEnv::default() };
        // Recency on the machine when the project says nothing.
        let e = editor(Some(&d), None, &[], &env);
        assert_eq!((e.value.as_str(), e.source), ("vscode", Source::Environment));
        // A marker beats recency; .idea picks the IDE of the project's language.
        std::fs::create_dir_all(d.join(".idea")).unwrap();
        std::fs::write(d.join("composer.json"), "{}").unwrap();
        let e = editor(Some(&d), None, &[], &env);
        assert_eq!((e.value.as_str(), e.source), ("phpstorm", Source::Project));
        // An editor that has the folder open beats markers.
        env.workspaces = vec![("cursor".into(), d.clone(), new)];
        let e = editor(Some(&d), None, &[], &env);
        assert_eq!((e.value.as_str(), e.source), ("cursor", Source::Project));
        // Running now beats "used most recently" when the project says nothing.
        let env = EditorEnv { installed: vec!["vscode".into(), "zed".into()], running: vec!["zed".into()], last_used: vec![("vscode".into(), new)], ..EditorEnv::default() };
        assert_eq!(editor(None, None, &[], &env).value, "zed");
        // Nothing at all.
        assert_eq!(editor(None, None, &[], &EditorEnv::default()).value, "vscode");
    }

    #[test]
    fn probe_reads_editor_state_under_home() {
        let home = tmp("home");
        let support = app_support(&home);
        let apps = home.join("Applications");
        for a in ["Visual Studio Code.app", "Cursor.app"] {
            std::fs::create_dir_all(apps.join(a)).unwrap();
        }
        let ws = support.join("Cursor/User/workspaceStorage/abc");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("workspace.json"), r#"{"folder": "file:///Users/me/my%20shop"}"#).unwrap();
        std::fs::create_dir_all(support.join("Code/User/globalStorage")).unwrap();
        std::fs::write(support.join("Code/User/globalStorage/state.vscdb"), "").unwrap();
        let jb = support.join("JetBrains/PhpStorm2025.1/options");
        std::fs::create_dir_all(&jb).unwrap();
        std::fs::write(jb.join("recentProjects.xml"), r#"<map><entry key="$USER_HOME$/Projects/shop"><value/></entry></map>"#).unwrap();
        let ps = "/Applications/Cursor.app/Contents/MacOS/Cursor\n/usr/bin/login\n";
        let env = probe_env_at(&home, &[apps], &[], Some(ps));
        assert_eq!(env.installed, vec!["vscode".to_owned(), "cursor".to_owned()]);
        assert_eq!(env.running, vec!["cursor".to_owned()]);
        assert!(env.workspaces.iter().any(|(e, p, _)| e == "cursor" && p == Path::new("/Users/me/my shop")));
        assert!(env.workspaces.iter().any(|(e, p, _)| e == "phpstorm" && *p == home.join("Projects/shop")));
        assert!(env.last_used.iter().any(|(e, _)| e == "vscode"));
        assert_eq!(editor_from_command("/usr/local/bin/code --wait"), Some("vscode".into()));
        assert_eq!(editor_from_command("vim"), None);
    }

    #[test]
    fn agents_window_is_the_shortest_with_enough_sessions() {
        let now = Utc::now();
        let h = |n: i64| now - chrono::Duration::hours(n);
        assert_eq!(agents_window(&[h(1), h(2), h(3)], now).value, "1");
        assert_eq!(agents_window(&[h(1), h(30), h(50)], now).value, "7");
        assert_eq!(agents_window(&[h(24 * 20)], now).value, "30");
        assert_eq!(agents_window(&[h(1)], now).value, "1");
        let none = agents_window(&[], now);
        assert_eq!((none.value.as_str(), none.source), ("7", Source::Default));
    }

    #[test]
    fn docs_language_from_events() {
        assert_eq!(language(&["typescript".into()]).unwrap().value, "node");
        assert_eq!(language(&["python".into(), "php".into()]).unwrap().value, "python");
        assert!(language(&["rust".into()]).is_none());
        assert!(language(&[]).is_none());
    }
}
