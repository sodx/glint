//! The static half of the map: which source files a checkout has, what each defines, who
//! mentions it, and whether a test does. Lexical on purpose (ADR 0006): one small regex family per
//! language, identifier sets for references. Imprecise, cheap, and enough to rank.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;

/// At most this many files are indexed; the rest are left out and the report says so.
pub const MAX_FILES: usize = 20_000;
/// Bigger files are generated or data, not code someone edits.
pub const MAX_FILE_BYTES: u64 = 512 * 1024;

/// Folders whose code is someone else's or a build output, even when committed.
const SKIP_DIRS: &[&str] = &[
    ".git", "node_modules", "vendor", "dist", "build", "target", ".venv", "venv", "env", "__pycache__", "third_party",
    "third-party", "generated", ".next", ".nuxt", "coverage", "Pods", ".gradle", ".idea", ".vscode", "site-packages",
    "bower_components", ".tox", ".mypy_cache", ".pytest_cache", "out",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    Rust,
    Python,
    Js,
    Php,
    Go,
    Ruby,
    Jvm,
    Swift,
    C,
    Elixir,
    Lua,
}

fn lang_of(path: &str) -> Option<Lang> {
    if path.ends_with(".min.js") || path.ends_with(".d.ts") {
        return None;
    }
    let ext = path.rsplit_once('.')?.1;
    Some(match ext {
        "rs" => Lang::Rust,
        "py" => Lang::Python,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "mts" | "cts" | "vue" | "svelte" => Lang::Js,
        "php" => Lang::Php,
        "go" => Lang::Go,
        "rb" => Lang::Ruby,
        "java" | "kt" | "kts" | "scala" | "cs" | "dart" | "groovy" => Lang::Jvm,
        "swift" => Lang::Swift,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "m" | "mm" => Lang::C,
        "ex" | "exs" => Lang::Elixir,
        "lua" => Lang::Lua,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefKind {
    Function,
    Type,
}

#[derive(Clone, Debug)]
pub struct Def {
    pub name: String,
    pub line: u32,
    pub kind: DefKind,
}

#[derive(Clone, Debug, Default)]
pub struct FileInfo {
    /// Path relative to the checkout, `/`-separated.
    pub path: String,
    /// References only count within one language family (a Python name in a Rust file is chance).
    pub lang: Lang,
    pub lines: u32,
    pub defs: Vec<Def>,
    /// A test file by its path (tests/, *_test.go, *.spec.ts, test_*.py, …).
    pub is_test: bool,
    /// Has tests inside (`#[cfg(test)]`, `#[test]`).
    pub inline_tests: bool,
    /// Other non-test files that mention this file's distinctive names or its module name.
    pub fan_in: u32,
    /// Some test mentions it (or it has inline tests). `None`: nothing distinctive to look for.
    pub tested: Option<bool>,
    /// Per definition: some test mentions its name. `None` when the name is too common to tell.
    pub def_tested: Vec<Option<bool>>,
}

impl FileInfo {
    pub fn functions(&self) -> impl Iterator<Item = (usize, &Def)> {
        self.defs.iter().enumerate().filter(|(_, d)| d.kind == DefKind::Function)
    }
}

/// The static map of one checkout.
#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<FileInfo>,
    /// More source files than [`MAX_FILES`].
    pub truncated: bool,
    /// The file list came from `git ls-files`.
    pub git_listed: bool,
}

const KEYWORDS: &[&str] = &[
    "if", "for", "while", "switch", "catch", "return", "function", "else", "new", "typeof", "with", "sizeof", "match", "elif",
    "foreach", "do", "try", "constructor", "super", "await", "yield", "delete", "throw", "case",
];

/// Names too common to count as a reference to one file.
const COMMON: &[&str] = &[
    "main", "init", "__init__", "new", "get", "set", "run", "test", "setup", "teardown", "render", "handle", "call", "update",
    "default", "from", "into", "clone", "drop", "fmt", "iter", "next", "build", "create", "index", "show", "store", "load",
    "save", "read", "write", "open", "close", "start", "stop", "parse", "apply", "list", "find", "make", "value", "data",
    "name", "type", "this", "self", "args", "error", "errors", "result", "config", "options", "props", "state", "item",
    "items", "len", "size", "text", "line", "lines", "path", "file", "files", "string", "number", "object", "array",
    "string", "with", "push", "insert", "remove", "clear", "reset", "check", "exec", "execute", "process", "send", "emit",
    "fetch", "request", "response", "handler", "callback", "event", "events", "mod", "lib", "utils", "util", "helpers",
    "helper", "types", "common", "base", "app", "core", "model", "models", "views", "view", "tests", "spec", "index",
];

const GENERIC_STEMS: &[&str] = &[
    "index", "main", "mod", "lib", "__init__", "utils", "util", "helpers", "types", "common", "base", "app", "config", "setup",
    "test", "tests", "conftest", "models", "views", "urls", "routes", "settings", "constants", "page", "layout", "server",
    "client", "style", "styles", "readme", "build",
];

macro_rules! re {
    ($($s:expr),* $(,)?) => {
        LazyLock::new(|| vec![$((Regex::new($s.0).expect("definition regex"), $s.1)),*])
    };
}

type Family = LazyLock<Vec<(Regex, DefKind)>>;
use DefKind::{Function as F, Type as T};

static RUST: Family = re![
    (r#"(?m)^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?(?:const[ \t]+)?(?:async[ \t]+)?(?:unsafe[ \t]+)?(?:extern[ \t]+"[^"]*"[ \t]+)?fn[ \t]+([A-Za-z_]\w*)"#, F),
    (r"(?m)^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?(?:struct|enum|trait|union)[ \t]+([A-Za-z_]\w*)", T),
];
static PYTHON: Family = re![
    (r"(?m)^[ \t]*(?:async[ \t]+)?def[ \t]+([A-Za-z_]\w*)", F),
    (r"(?m)^[ \t]*class[ \t]+([A-Za-z_]\w*)", T),
];
static JS: Family = re![
    (r"(?m)^[ \t]*(?:export[ \t]+)?(?:default[ \t]+)?(?:async[ \t]+)?function[ \t]*\*?[ \t]*([A-Za-z_$][\w$]*)", F),
    (r"(?m)^[ \t]*(?:export[ \t]+)?(?:const|let|var)[ \t]+([A-Za-z_$][\w$]*)[ \t]*(?::[^=]+)?=[ \t]*(?:async[ \t]+)?(?:function\b|\([^)]*\)[^=]*=>|[A-Za-z_$][\w$]*[ \t]*=>)", F),
    (r"(?m)^[ \t]+(?:(?:public|private|protected|static|readonly|override|async)[ \t]+)*(?:get[ \t]+|set[ \t]+)?([A-Za-z_$][\w$]*)[ \t]*\([^)]*\)[^{;=]*\{[ \t]*$", F),
    (r"(?m)^[ \t]*(?:export[ \t]+)?(?:default[ \t]+)?(?:abstract[ \t]+)?(?:class|interface)[ \t]+([A-Za-z_$][\w$]*)", T),
];
static PHP: Family = re![
    (r"(?m)\bfunction[ \t]+&?[ \t]*([A-Za-z_]\w*)[ \t]*\(", F),
    (r"(?m)^[ \t]*(?:abstract[ \t]+|final[ \t]+|readonly[ \t]+)*(?:class|interface|trait|enum)[ \t]+([A-Za-z_]\w*)", T),
];
static GO: Family = re![
    (r"(?m)^func[ \t]+(?:\([^)]*\)[ \t]*)?([A-Za-z_]\w*)", F),
    (r"(?m)^type[ \t]+([A-Za-z_]\w*)", T),
];
static RUBY: Family = re![
    (r"(?m)^[ \t]*def[ \t]+(?:self\.)?([A-Za-z_]\w*[?!]?)", F),
    (r"(?m)^[ \t]*(?:class|module)[ \t]+([A-Z]\w*)", T),
];
static JVM: Family = re![
    (r"(?m)^[ \t]*(?:(?:public|private|protected|internal|static|final|abstract|override|open|virtual|async|synchronized|suspend|inline|operator|sealed|partial)[ \t]+)*(?:fun|def)[ \t]+(?:<[^>]*>[ \t]*)?(?:[\w.]+\.)?([A-Za-z_]\w*)", F),
    (r"(?m)^[ \t]*(?:(?:public|private|protected|internal|static|final|abstract|override|virtual|async|synchronized)[ \t]+)+[\w<>\[\],.? ]+?[ \t]+([A-Za-z_]\w*)[ \t]*\(", F),
    (r"(?m)^[ \t]*(?:(?:public|private|protected|internal|static|final|abstract|sealed|data|open|partial)[ \t]+)*(?:class|interface|enum|record|struct|object|trait)[ \t]+([A-Za-z_]\w*)", T),
];
static SWIFT: Family = re![
    (r"(?m)^[ \t]*(?:(?:public|private|fileprivate|internal|open|static|final|override|class|mutating|@\w+)[ \t]+)*func[ \t]+([A-Za-z_]\w*)", F),
    (r"(?m)^[ \t]*(?:(?:public|private|fileprivate|internal|open|final)[ \t]+)*(?:class|struct|enum|protocol|actor)[ \t]+([A-Za-z_]\w*)", T),
];
static C: Family = re![
    (r"(?m)^[A-Za-z_][\w:<>,*& \t]*?[ \t*&]([A-Za-z_][\w:~]*)[ \t]*\([^;]*\)[ \t]*(?:const[ \t]*)?(?:noexcept[ \t]*)?\{?[ \t]*$", F),
    (r"(?m)^[ \t]*(?:typedef[ \t]+)?(?:struct|class|enum|union)[ \t]+([A-Za-z_]\w*)[^;]*$", T),
];
static ELIXIR: Family = re![
    (r"(?m)^[ \t]*defp?[ \t]+([a-z_]\w*[?!]?)", F),
    (r"(?m)^[ \t]*defmodule[ \t]+([A-Z][\w.]*)", T),
];
static LUA: Family = re![(r"(?m)^[ \t]*(?:local[ \t]+)?function[ \t]+(?:[\w.]+[.:])?([A-Za-z_]\w*)", F),];

fn family(l: Lang) -> &'static [(Regex, DefKind)] {
    match l {
        Lang::Rust => &RUST,
        Lang::Python => &PYTHON,
        Lang::Js => &JS,
        Lang::Php => &PHP,
        Lang::Go => &GO,
        Lang::Ruby => &RUBY,
        Lang::Jvm => &JVM,
        Lang::Swift => &SWIFT,
        Lang::C => &C,
        Lang::Elixir => &ELIXIR,
        Lang::Lua => &LUA,
    }
}

/// Definitions in `text`, in line order, one per name and line.
fn definitions(lang: Lang, text: &str) -> Vec<Def> {
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let line_of = |at: usize| u32::try_from(starts.partition_point(|&s| s <= at)).unwrap_or(u32::MAX);
    let mut out: Vec<Def> = Vec::new();
    for (re, kind) in family(lang) {
        for c in re.captures_iter(text) {
            let Some(m) = c.get(1) else { continue };
            let name = m.as_str();
            if KEYWORDS.contains(&name) {
                continue;
            }
            out.push(Def { name: name.to_owned(), line: line_of(m.start()), kind: *kind });
        }
    }
    out.sort_by(|a, b| a.line.cmp(&b.line).then(a.name.cmp(&b.name)));
    out.dedup_by(|a, b| a.line == b.line && a.name == b.name);
    out
}

/// Identifiers of three or more characters.
fn identifiers(text: &str) -> HashSet<&str> {
    let b = text.as_bytes();
    let mut out = HashSet::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            if i - s >= 3 {
                out.insert(&text[s..i]);
            }
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// A definition name specific enough to count as a reference: compound (`fee_for`, `addItem`)
/// and five characters or more, or one word of seven or more (`Pricing`).
fn distinctive(n: &str) -> bool {
    let b = n.as_bytes();
    let compound = n.trim_start_matches('_').contains('_') || b.windows(2).any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase());
    (compound && n.len() >= 5) || n.len() >= 7
}

/// A test file by its path alone.
pub fn is_test_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let mut parts: Vec<&str> = lower.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    if parts.iter().any(|d| matches!(*d, "test" | "tests" | "__tests__" | "spec" | "specs" | "testing" | "e2e" | "__mocks__")) {
        return true;
    }
    let stem = name.split('.').next().unwrap_or_default();
    let orig_name = path.rsplit('/').next().unwrap_or_default();
    let orig_stem = orig_name.split('.').next().unwrap_or_default();
    stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem.ends_with("_spec")
        || stem == "conftest"
        || name.contains(".test.")
        || name.contains(".spec.")
        || orig_stem.ends_with("Test")
        || orig_stem.ends_with("Tests")
        || orig_stem.ends_with("Spec")
}

fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.split('.').next().unwrap_or(name)
}

fn skipped(path: &str) -> bool {
    path.split('/').rev().skip(1).any(|d| SKIP_DIRS.contains(&d) || (d.starts_with('.') && d != "." && d != ".."))
}

/// Source files of the checkout, relative, sorted: `git ls-files` (tracked plus untracked that are
/// not ignored), else a walk of the folder.
fn list_files(root: &Path) -> (Vec<String>, bool) {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "core.quotePath=false", "ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .output();
    if let Ok(o) = out
        && o.status.success()
    {
        let mut files: Vec<String> = o
            .stdout
            .split(|&b| b == 0)
            .filter(|p| !p.is_empty())
            .filter_map(|p| std::str::from_utf8(p).ok())
            .filter(|p| lang_of(p).is_some() && !skipped(p))
            .map(str::to_owned)
            .collect();
        files.sort();
        files.dedup();
        return (files, true);
    }
    let mut files = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(root.join(&rel)) else { continue };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(ft) = entry.file_type() else { continue };
            let child = rel.join(&name);
            if ft.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) && !name.starts_with('.') {
                    stack.push(child);
                }
            } else if ft.is_file() {
                let p = child.to_string_lossy().replace('\\', "/");
                if lang_of(&p).is_some() {
                    files.push(p);
                }
            }
        }
        if files.len() > MAX_FILES * 2 {
            break;
        }
    }
    files.sort();
    (files, false)
}

/// Indexes the checkout at `root`. Blocking: call it off the async runtime.
pub fn scan(root: &Path) -> Scan {
    let (mut list, git_listed) = list_files(root);
    let truncated = list.len() > MAX_FILES;
    list.truncate(MAX_FILES);

    let mut files: Vec<FileInfo> = Vec::with_capacity(list.len());
    let mut texts: Vec<String> = Vec::with_capacity(list.len());
    for rel in list {
        let full = root.join(&rel);
        if std::fs::metadata(&full).map(|m| m.len() > MAX_FILE_BYTES).unwrap_or(true) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&full) else { continue };
        if bytes.contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let lang = lang_of(&rel).unwrap_or(Lang::C);
        let defs = definitions(lang, &text);
        let lines = u32::try_from(text.lines().count()).unwrap_or(u32::MAX);
        let inline_tests = lang == Lang::Rust && (text.contains("#[cfg(test)]") || text.contains("#[test]"));
        files.push(FileInfo { is_test: is_test_path(&rel), inline_tests, path: rel, lang, lines, defs, ..FileInfo::default() });
        texts.push(text);
    }
    link(&mut files, &texts);
    Scan { files, truncated, git_listed }
}

/// Fan-in and test references from the files' identifier sets.
fn link(files: &mut [FileInfo], texts: &[String]) {
    let words: Vec<HashSet<&str>> = texts.iter().map(|t| identifiers(t)).collect();
    // how many files of each language mention a word: a name most of them say is no reference
    let mut df: HashMap<(Lang, &str), u32> = HashMap::new();
    let mut per_lang: HashMap<Lang, u32> = HashMap::new();
    for (f, ws) in files.iter().zip(&words) {
        *per_lang.entry(f.lang).or_default() += 1;
        for w in ws {
            *df.entry((f.lang, *w)).or_default() += 1;
        }
    }
    let rare = |lang: Lang, n: &str| {
        let total = per_lang.get(&lang).copied().unwrap_or(0);
        df.get(&(lang, n)).copied().unwrap_or(0) <= (total / 5).max(3)
    };
    // name → files defining it (or named after it); distinctive when few files claim it
    let mut claims: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        if f.is_test {
            continue;
        }
        let mut names: HashSet<&str> = f.defs.iter().map(|d| d.name.as_str()).filter(|n| distinctive(n)).collect();
        let s = stem(&f.path);
        if s.len() >= 4 && !GENERIC_STEMS.contains(&s.to_ascii_lowercase().as_str()) {
            names.insert(s);
        }
        for n in names {
            if !COMMON.contains(&n.to_ascii_lowercase().as_str()) && rare(f.lang, n) {
                claims.entry(n.to_owned()).or_default().push(i);
            }
        }
    }
    claims.retain(|_, v| v.len() <= 3);

    let mut referrers: Vec<HashSet<usize>> = vec![HashSet::new(); files.len()];
    let mut tested: Vec<bool> = vec![false; files.len()];
    let mut test_words: HashSet<(Lang, &str)> = HashSet::new();
    for (j, words) in words.into_iter().enumerate() {
        for w in &words {
            if let Some(owners) = claims.get(*w) {
                for &i in owners {
                    if i == j || files[i].lang != files[j].lang {
                        continue;
                    }
                    if files[j].is_test {
                        tested[i] = true;
                    } else {
                        referrers[i].insert(j);
                    }
                }
            }
        }
        if files[j].is_test {
            test_words.extend(words.into_iter().map(|w| (files[j].lang, w)));
        }
    }
    for (i, f) in files.iter_mut().enumerate() {
        f.fan_in = u32::try_from(referrers[i].len()).unwrap_or(u32::MAX);
        let distinctive = |n: &str| claims.contains_key(n);
        f.def_tested = f
            .defs
            .iter()
            .map(|d| if f.inline_tests || test_words.contains(&(f.lang, d.name.as_str())) { Some(true) } else if distinctive(&d.name) { Some(false) } else { None })
            .collect();
        let has_functions = f.defs.iter().any(|d| d.kind == DefKind::Function);
        let anything = f.defs.iter().any(|d| distinctive(&d.name)) || distinctive(stem(&f.path));
        f.tested = if f.is_test {
            None
        } else if f.inline_tests || tested[i] {
            Some(true)
        } else if has_functions && anything {
            Some(false)
        } else {
            None
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_definitions_per_language() {
        let names = |l, t| definitions(l, t).into_iter().map(|d| (d.name, d.line)).collect::<Vec<_>>();
        assert_eq!(names(Lang::Rust, "pub fn alpha() {}\nstruct Beta;\n  pub(crate) async fn gamma() {}"), [("alpha".into(), 1), ("Beta".into(), 2), ("gamma".into(), 3)]);
        assert_eq!(names(Lang::Python, "class Pricing:\n    def fee_for(self):\n        pass\nasync def go():"), [("Pricing".into(), 1), ("fee_for".into(), 2), ("go".into(), 4)]);
        let js = "export function total(a) {}\nconst sum = (a, b) => a + b;\nclass Cart {\n  addItem(x) {\n    if (x) {\n    }\n  }\n}";
        assert_eq!(names(Lang::Js, js), [("total".into(), 1), ("sum".into(), 2), ("Cart".into(), 3), ("addItem".into(), 4)]);
        assert_eq!(names(Lang::Php, "<?php\nclass Order {\n  public function store(Request $r) {}\n}"), [("Order".into(), 2), ("store".into(), 3)]);
        assert_eq!(names(Lang::Go, "func Handle(w http.ResponseWriter) {}\nfunc (s *Srv) Serve() {}"), [("Handle".into(), 1), ("Serve".into(), 2)]);
    }

    #[test]
    fn tells_test_files_by_path() {
        for t in ["tests/a.rs", "src/__tests__/x.ts", "app/test_pricing.py", "cart.spec.ts", "pkg/a_test.go", "src/OrderTest.php", "conftest.py"] {
            assert!(is_test_path(t), "{t}");
        }
        for t in ["src/pricing.py", "src/testing_utils_not.rs", "lib/contest.js", "src/attest.go"] {
            assert!(!is_test_path(t), "{t}");
        }
    }

    #[test]
    fn links_references_and_tests() {
        let files = [("app/pricing.py", "def fee_for(region):\n    return RATES[region]\n"), ("app/checkout.py", "from app.pricing import fee_for\ndef post_checkout():\n    fee_for('EU')\n"), ("app/orders.py", "import pricing\ndef list_orders():\n    pass\n"), ("tests/test_checkout.py", "from app.checkout import post_checkout\ndef test_it():\n    post_checkout()\n")];
        let mut infos: Vec<FileInfo> = files
            .iter()
            .map(|(p, t)| FileInfo { path: (*p).into(), lang: Lang::Python, defs: definitions(Lang::Python, t), is_test: is_test_path(p), ..FileInfo::default() })
            .collect();
        let texts: Vec<String> = files.iter().map(|(_, t)| (*t).to_owned()).collect();
        link(&mut infos, &texts);
        assert_eq!(infos[0].fan_in, 2, "checkout uses fee_for, orders imports pricing");
        assert_eq!(infos[0].tested, Some(false));
        assert_eq!(infos[1].tested, Some(true));
        assert_eq!(infos[1].def_tested, [Some(true)]);
        assert_eq!(infos[2].tested, Some(false));
        assert_eq!(infos[3].tested, None);
    }
}
