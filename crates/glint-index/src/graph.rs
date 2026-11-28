//! The checkout's graph: which file imports which, and which function calls which.
//!
//! Imports resolve per language (relative paths, Python and Lua modules, Rust `mod`/`use`, Go
//! package folders, Java/Kotlin/Scala/C#/PHP packages and namespaces, Elixir modules). A call
//! resolves by name, nearest first: a definition in the same file, then one in a file it imports,
//! then the only one of that name in the repository (same language family). Two to five
//! candidates give ambiguous edges to each; more, or none, give no edge (a library call).

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::parse::{Grammar, RefKind};
use crate::scan::{DefKind, FileRecord, Lang};

/// A name with more definitions than this is too common to guess.
const MAX_CANDIDATES: usize = 5;
/// A Go package or C# namespace links to at most this many of its files.
const MAX_PACKAGE_FILES: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct DefId {
    pub file: u32,
    pub def: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Call {
    pub from_file: u32,
    /// The calling function; `None` at a file's top level.
    pub from: Option<DefId>,
    pub to: DefId,
    pub line: u32,
    /// One of several definitions with that name; not sure which.
    pub ambiguous: bool,
    pub kind: RefKind,
}

#[derive(Debug, Default)]
pub struct Graph {
    pub calls: Vec<Call>,
    /// (from file, to file), deduplicated.
    pub imports: Vec<(u32, u32)>,
    /// Per file: indexes into `imports` going out, and coming in.
    pub imports_of: Vec<Vec<u32>>,
    pub imported_by: Vec<Vec<u32>>,
    /// Per file, per definition: indexes into `calls` arriving at it / leaving it.
    pub callers: Vec<Vec<Vec<u32>>>,
    pub callees: Vec<Vec<Vec<u32>>>,
}

fn dir(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.split('.').next().unwrap_or(name)
}

/// `a/b/../c/./d` → `a/c/d`; `None` when it climbs above the root.
fn normalize(path: &str) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            p => out.push(p),
        }
    }
    Some(out.join("/"))
}

fn join(base: &str, rel: &str) -> Option<String> {
    normalize(&if base.is_empty() { rel.to_owned() } else { format!("{base}/{rel}") })
}

struct Files<'a> {
    by_path: HashMap<&'a str, u32>,
    by_name: HashMap<&'a str, Vec<u32>>,
    by_dir: HashMap<&'a str, Vec<u32>>,
    by_package: HashMap<&'a str, Vec<u32>>,
    paths: Vec<&'a str>,
}

impl<'a> Files<'a> {
    fn new(records: &'a [FileRecord]) -> Self {
        let mut f = Files { by_path: HashMap::new(), by_name: HashMap::new(), by_dir: HashMap::new(), by_package: HashMap::new(), paths: Vec::new() };
        for (i, r) in records.iter().enumerate() {
            let i = u32::try_from(i).unwrap_or(u32::MAX);
            f.paths.push(&r.path);
            f.by_path.insert(&r.path, i);
            f.by_name.entry(r.path.rsplit('/').next().unwrap_or(&r.path)).or_default().push(i);
            f.by_dir.entry(dir(&r.path)).or_default().push(i);
            if let Some(p) = &r.package {
                f.by_package.entry(p.as_str()).or_default().push(i);
            }
        }
        f
    }

    fn exact(&self, p: &str) -> Option<u32> {
        self.by_path.get(p).copied()
    }

    /// The file whose path ends with `/suffix` (or is it); with several, the one nearest `from`.
    fn suffix(&self, suffix: &str, from: &str) -> Option<u32> {
        if let Some(i) = self.exact(suffix) {
            return Some(i);
        }
        let name = suffix.rsplit('/').next()?;
        let hits: Vec<u32> = self.by_name.get(name)?.iter().copied().filter(|&i| self.paths[i as usize].ends_with(&format!("/{suffix}"))).collect();
        let shared = |i: u32| self.paths[i as usize].chars().zip(from.chars()).take_while(|(a, b)| a == b).count();
        hits.into_iter().max_by_key(|&i| shared(i))
    }

    fn first(&self, candidates: &[String], from: &str) -> Option<u32> {
        candidates.iter().find_map(|c| self.exact(c)).or_else(|| candidates.iter().find_map(|c| self.suffix(c, from)))
    }
}

const JS_EXT: &[&str] = &["", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts", "/index.ts", "/index.tsx", "/index.js", "/index.jsx"];

/// The files an import names, from the importing file `from`.
fn resolve(files: &Files, from: &FileRecord, spec: &str) -> Vec<u32> {
    let here = dir(&from.path);
    let one = |x: Option<u32>| x.into_iter().collect::<Vec<_>>();
    let Some(g) = from.grammar else { return Vec::new() };
    match g {
        Grammar::Python => {
            let dots = spec.chars().take_while(|c| *c == '.').count();
            let rest = spec[dots..].replace('.', "/");
            let base = if dots == 0 {
                String::new()
            } else {
                let mut b = here.to_owned();
                for _ in 1..dots {
                    b = dir(&b).to_owned();
                }
                b
            };
            let p = if rest.is_empty() { base.clone() } else { join(&base, &rest).unwrap_or_default() };
            let c = [format!("{p}.py"), format!("{p}/__init__.py")];
            one(if dots > 0 { c.iter().find_map(|x| files.exact(x)) } else { files.first(&c, &from.path) })
        }
        Grammar::JavaScript | Grammar::TypeScript | Grammar::Tsx => {
            let (base, rel) = if spec.starts_with('.') {
                (Some(here), spec)
            } else if let Some(r) = spec.strip_prefix("@/").or_else(|| spec.strip_prefix("~/")) {
                (None, r)
            } else {
                return Vec::new(); // a package
            };
            match base {
                Some(b) => one(join(b, rel).and_then(|p| JS_EXT.iter().find_map(|e| files.exact(&format!("{p}{e}"))))),
                None => one(JS_EXT.iter().find_map(|e| files.suffix(&format!("src/{rel}{e}"), &from.path).or_else(|| files.suffix(&format!("{rel}{e}"), &from.path)))),
            }
        }
        Grammar::Rust => rust(files, from, spec),
        Grammar::Go => {
            // the folder whose path ends with the most of the import path
            let segs: Vec<&str> = spec.split('/').collect();
            for k in (1..=segs.len()).rev() {
                let tail = segs[segs.len() - k..].join("/");
                let go_dir = |d: &str| files.by_dir[d].iter().any(|&i| files.paths[i as usize].ends_with(".go"));
                let dirs: Vec<&&str> = files.by_dir.keys().filter(|d| (**d == tail || d.ends_with(&format!("/{tail}"))) && go_dir(d)).collect();
                if dirs.len() == 1 {
                    return files.by_dir[*dirs[0]].iter().copied().filter(|&i| files.paths[i as usize].ends_with(".go") && !files.paths[i as usize].ends_with("_test.go")).take(MAX_PACKAGE_FILES).collect();
                }
                if dirs.len() > 1 || k == 1 {
                    break;
                }
            }
            Vec::new()
        }
        Grammar::Php => {
            if spec.contains('/') || spec.ends_with(".php") {
                let p = spec.trim_start_matches('/');
                return one(join(here, p).and_then(|x| files.exact(&x)).or_else(|| files.suffix(p, &from.path)));
            }
            let (ns, name) = spec.rsplit_once('\\').unwrap_or(("", spec));
            let in_ns = files.by_package.get(ns).and_then(|l| l.iter().copied().find(|&i| stem(files.paths[i as usize]) == name));
            one(in_ns.or_else(|| {
                let path = spec.replace('\\', "/");
                let segs: Vec<&str> = path.split('/').collect();
                (1..segs.len()).find_map(|k| files.suffix(&format!("{}.php", segs[k..].join("/")), &from.path))
            }))
        }
        Grammar::Java | Grammar::Kotlin | Grammar::Scala => {
            if let Some(pkg) = spec.strip_suffix(".*") {
                return files.by_package.get(pkg).map(|l| l.iter().copied().take(MAX_PACKAGE_FILES).collect()).unwrap_or_default();
            }
            let (pkg, name) = spec.rsplit_once('.').unwrap_or(("", spec));
            let in_pkg = files.by_package.get(pkg).and_then(|l| l.iter().copied().find(|&i| stem(files.paths[i as usize]) == name));
            one(in_pkg.or_else(|| {
                let p = spec.replace('.', "/");
                ["java", "kt", "scala"].iter().find_map(|e| files.suffix(&format!("{p}.{e}"), &from.path))
            }))
        }
        Grammar::CSharp => files.by_package.get(spec).map(|l| l.iter().copied().take(MAX_PACKAGE_FILES).collect()).unwrap_or_default(),
        Grammar::C | Grammar::Cpp => one(join(here, spec).and_then(|p| files.exact(&p)).or_else(|| files.suffix(spec.trim_start_matches("./"), &from.path))),
        Grammar::Ruby => {
            let p = if spec.ends_with(".rb") { spec.to_owned() } else { format!("{spec}.rb") };
            one(join(here, &p).and_then(|x| files.exact(&x)).or_else(|| files.suffix(p.trim_start_matches("./"), &from.path)))
        }
        Grammar::Elixir => one(files.by_package.get(spec).and_then(|l| l.first().copied())),
        Grammar::Lua => {
            let p = spec.replace('.', "/");
            one(files.first(&[format!("{p}.lua"), format!("{p}/init.lua")], &from.path))
        }
        Grammar::Bash => {
            // `"$(dirname "$0")/lib.sh"`, `${DIR}/lib.sh`: the part after the variable
            let unquoted = spec.replace(['"', '\''], "");
            let p = unquoted.rsplit_once(['}', ')']).map_or(unquoted.as_str(), |(_, r)| r).trim_start_matches('/');
            if p.is_empty() || p.contains('$') {
                return Vec::new();
            }
            one(join(here, p).and_then(|x| files.exact(&x)).or_else(|| files.suffix(p.trim_start_matches("./"), &from.path)))
        }
        Grammar::Swift => Vec::new(),
    }
}

/// Rust: `mod x;` is a file next to this one; `use crate::a::b::C` (also `super::`, `self::` and
/// another crate of the workspace) is the deepest file that path names.
fn rust(files: &Files, from: &FileRecord, spec: &str) -> Vec<u32> {
    let here = dir(&from.path);
    let s = stem(&from.path);
    let module_dir = if matches!(s, "mod" | "lib" | "main") { here.to_owned() } else { format!("{here}/{s}").trim_start_matches('/').to_owned() };
    if let Some(m) = spec.strip_prefix("mod ") {
        let c = [format!("{module_dir}/{m}.rs"), format!("{module_dir}/{m}/mod.rs")];
        return c.iter().find_map(|x| files.exact(x.trim_start_matches('/'))).into_iter().collect();
    }
    let segs: Vec<&str> = spec.split("::").filter(|x| !x.is_empty()).collect();
    let Some((&head, rest)) = segs.split_first() else { return Vec::new() };
    let base = match head {
        "crate" => {
            // the crate's src folder: the nearest ancestor named src
            let mut d = here;
            while !d.is_empty() && !d.ends_with("src") {
                d = dir(d);
            }
            if d.is_empty() && !here.starts_with("src") { here.to_owned() } else { d.to_owned() }
        }
        "super" => dir(&module_dir).to_owned(),
        "self" => module_dir,
        "std" | "core" | "alloc" => return Vec::new(),
        other => {
            let dashed = other.replace('_', "-");
            match [format!("{dashed}/src/lib.rs"), format!("{other}/src/lib.rs")].iter().find_map(|c| files.suffix(c, &from.path)) {
                Some(lib) => dir(files.paths[lib as usize]).to_owned(),
                None => return Vec::new(),
            }
        }
    };
    for k in (1..=rest.len()).rev() {
        let p = format!("{base}/{}", rest[..k].join("/"));
        let p = p.trim_start_matches('/');
        if let Some(i) = files.exact(&format!("{p}.rs")).or_else(|| files.exact(&format!("{p}/mod.rs"))) {
            return vec![i];
        }
    }
    // `use other_crate::Thing` names the crate root
    let root = [format!("{base}/lib.rs"), format!("{base}/main.rs")];
    if head != "crate" && head != "super" && head != "self" {
        return root.iter().find_map(|x| files.exact(x.trim_start_matches('/'))).into_iter().collect();
    }
    Vec::new()
}

/// A name specific enough to find across the repository when called on a value: compound
/// (`fee_for`, `addItem`) and six characters or more.
fn distinctive(n: &str) -> bool {
    let b = n.as_bytes();
    n.len() >= 6 && (n.trim_start_matches('_').contains('_') || b.windows(2).any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase()))
}

fn family(l: Lang) -> Lang {
    l
}

/// Builds the graph of `records` (paths unique).
pub fn build(records: &[FileRecord]) -> Graph {
    let files = Files::new(records);
    let n = records.len();
    let mut g = Graph {
        imports_of: vec![Vec::new(); n],
        imported_by: vec![Vec::new(); n],
        callers: records.iter().map(|r| vec![Vec::new(); r.defs.len()]).collect(),
        callees: records.iter().map(|r| vec![Vec::new(); r.defs.len()]).collect(),
        ..Graph::default()
    };
    // imports
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    let mut imported: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (i, r) in records.iter().enumerate() {
        let i = u32::try_from(i).unwrap_or(u32::MAX);
        for imp in &r.imports {
            for t in resolve(&files, r, &imp.spec) {
                if t != i && seen.insert((i, t)) {
                    let k = u32::try_from(g.imports.len()).unwrap_or(u32::MAX);
                    g.imports.push((i, t));
                    g.imports_of[i as usize].push(k);
                    g.imported_by[t as usize].push(k);
                    imported[i as usize].push(t);
                }
            }
        }
    }
    // through barrels: `use crate_name::Hub` lands on lib.rs, which re-exports hub.rs; a call
    // may reach what a barrel (lib.rs, mod.rs, __init__.py, index.ts) imports
    let barrel = |i: u32| matches!(stem(&records[i as usize].path), "lib" | "mod" | "__init__" | "index");
    let reach: Vec<HashSet<u32>> = imported
        .iter()
        .map(|direct| {
            let mut r: HashSet<u32> = direct.iter().copied().collect();
            for &t in direct.iter().filter(|&&t| barrel(t)) {
                r.extend(imported[t as usize].iter().copied());
            }
            r
        })
        .collect();
    // definitions by name, per language family
    let mut by_name: HashMap<(Lang, &str), Vec<DefId>> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        if r.grammar.is_none() {
            continue;
        }
        for (d, def) in r.defs.iter().enumerate() {
            let id = DefId { file: u32::try_from(i).unwrap_or(u32::MAX), def: u32::try_from(d).unwrap_or(u32::MAX) };
            by_name.entry((family(r.lang), def.name.as_str())).or_default().push(id);
        }
    }
    let wants = |kind: RefKind, d: DefKind| match kind {
        RefKind::Call => d == DefKind::Function,
        RefKind::New | RefKind::Type => d == DefKind::Type,
    };
    for (i, r) in records.iter().enumerate() {
        let fi = u32::try_from(i).unwrap_or(u32::MAX);
        let mut done: HashSet<(Option<u32>, u32, u32)> = HashSet::new(); // (caller, file, def) once per caller
        for rf in &r.refs {
            let Some(all) = by_name.get(&(family(r.lang), rf.name.as_str())) else { continue };
            // a constructor call `Pricing()` is a call to the class in Python, Kotlin, Scala…
            let kinded: Vec<DefId> = all.iter().copied().filter(|d| wants(rf.kind, records[d.file as usize].defs[d.def as usize].kind) || (rf.kind == RefKind::Call && records[d.file as usize].defs[d.def as usize].kind == DefKind::Type)).collect();
            let local: Vec<DefId> = kinded.iter().copied().filter(|d| d.file == fi).collect();
            // beyond this file and its direct imports, names every type has (`default`, `new`,
            // `from`, `clone`) are some library's far more often than ours
            let universal = crate::scan::COMMON.contains(&rf.name.to_ascii_lowercase().as_str());
            // `.ok()`, `.map()`, `.get()` through a barrel: a library's, not ours
            let loose = rf.member && rf.name.len() < 5;
            let via_import: Vec<DefId> = kinded.iter().copied().filter(|d| imported[i].contains(&d.file) || (!universal && !loose && reach[i].contains(&d.file))).collect();
            let anywhere: Vec<DefId> = kinded.iter().copied().filter(|d| !records[d.file as usize].is_test || d.file == fi).collect();
            let (targets, ambiguous) = if !local.is_empty() {
                (vec![local[0]], false)
            } else if via_import.len() == 1 {
                (via_import, false)
            } else if !via_import.is_empty() && via_import.len() <= MAX_CANDIDATES {
                (via_import, true)
            } else if universal || (rf.member && !distinctive(&rf.name)) {
                continue; // `.map()`, `.get()`: a library method far more often than ours
            } else if anywhere.len() == 1 {
                (anywhere, false)
            } else if anywhere.len() > 1 && anywhere.len() <= MAX_CANDIDATES {
                (anywhere, true)
            } else {
                continue;
            };
            let from = rf.caller.map(|c| DefId { file: fi, def: c });
            for to in targets {
                if from == Some(to) || !done.insert((rf.caller, to.file, to.def)) {
                    continue; // recursion, or this caller already calls it
                }
                let k = u32::try_from(g.calls.len()).unwrap_or(u32::MAX);
                g.callers[to.file as usize][to.def as usize].push(k);
                if let Some(f) = from {
                    g.callees[f.file as usize][f.def as usize].push(k);
                }
                g.calls.push(Call { from_file: fi, from, to, line: rf.line, ambiguous, kind: rf.kind });
            }
        }
    }
    g
}

impl Graph {
    /// Other non-test files that call into `file` (sure edges only) or import it.
    pub fn dependents(&self, records: &[FileRecord], file: u32) -> HashSet<u32> {
        let mut out: HashSet<u32> = self.imported_by[file as usize].iter().map(|&k| self.imports[k as usize].0).collect();
        for per_def in &self.callers[file as usize] {
            for &k in per_def {
                let c = &self.calls[k as usize];
                if !c.ambiguous {
                    out.insert(c.from_file);
                }
            }
        }
        out.remove(&file);
        out.retain(|&f| !records[f as usize].is_test);
        out
    }

    /// A test file reaches `file`: imports it or calls into it.
    pub fn tested(&self, records: &[FileRecord], file: u32) -> bool {
        self.imported_by[file as usize].iter().any(|&k| records[self.imports[k as usize].0 as usize].is_test)
            || self.callers[file as usize].iter().flatten().any(|&k| records[self.calls[k as usize].from_file as usize].is_test)
    }

    /// A test file calls this definition.
    pub fn def_tested(&self, records: &[FileRecord], file: u32, def: u32) -> bool {
        self.callers[file as usize][def as usize].iter().any(|&k| records[self.calls[k as usize].from_file as usize].is_test)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::parse::{Import, parse};
    use crate::scan::lang_of;

    pub(crate) fn rec(path: &str, text: &str) -> FileRecord {
        let g = crate::parse::grammar_of(path);
        let p = g.and_then(|g| parse(g, text)).unwrap_or_default();
        FileRecord {
            path: path.into(),
            lang: lang_of(path).unwrap_or_default(),
            grammar: g,
            is_test: crate::scan::is_test_path(path),
            defs: p.defs,
            refs: p.refs,
            imports: p.imports,
            package: p.package,
            ..FileRecord::default()
        }
    }

    #[test]
    fn paths_normalize() {
        assert_eq!(normalize("a/b/../c/./d").as_deref(), Some("a/c/d"));
        assert_eq!(normalize("../x"), None);
    }

    #[test]
    fn imports_resolve_per_language() {
        let rs = [
            rec("crates/a/src/lib.rs", "mod hub;\npub mod sub;\nuse crate::hub::Hub;\n"),
            rec("crates/a/src/hub.rs", "pub struct Hub;\nuse super::sub::deep::Thing;\n"),
            rec("crates/a/src/sub/mod.rs", "pub mod deep;\n"),
            rec("crates/a/src/sub/deep.rs", "pub struct Thing;\n"),
            rec("crates/b/src/main.rs", "use a::hub::Hub;\nuse std::io;\n"),
            rec("web/src/cart.ts", "import { total } from './lib/total';\nimport x from '@/util';\nimport React from 'react';\n"),
            rec("web/src/lib/total.ts", "export function total() {}\n"),
            rec("web/src/util/index.ts", "export default 1;\n"),
            rec("app/checkout.py", "from .pricing import fee_for\nimport app.orders\n"),
            rec("app/pricing.py", "def fee_for(): pass\n"),
            rec("app/orders.py", "def list_orders(): pass\n"),
            rec("src/main/java/shop/Cart.java", "package shop;\nimport shop.tax.Rates;\nclass Cart {}\n"),
            rec("src/main/java/shop/tax/Rates.java", "package shop.tax;\nclass Rates {}\n"),
            rec("app/Http/OrderController.php", "<?php\nnamespace App\\Http;\nuse App\\Models\\Order;\n"),
            rec("app/Models/Order.php", "<?php\nnamespace App\\Models;\nclass Order {}\n"),
            rec("cmd/shop/main.go", "package main\nimport \"example.com/shop/tax\"\n"),
            rec("tax/rate.go", "package tax\nfunc Rate() int { return 1 }\n"),
            rec("tax/rate_test.go", "package tax\n"),
            rec("scripts/build.sh", "source \"$(dirname \"$0\")/lib.sh\"\n"),
            rec("scripts/lib.sh", "compile() { :; }\n"),
        ];
        let g = build(&rs);
        let edges: HashSet<(&str, &str)> = g.imports.iter().map(|(a, b)| (rs[*a as usize].path.as_str(), rs[*b as usize].path.as_str())).collect();
        for want in [
            ("crates/a/src/lib.rs", "crates/a/src/hub.rs"),
            ("crates/a/src/lib.rs", "crates/a/src/sub/mod.rs"),
            ("crates/a/src/hub.rs", "crates/a/src/sub/deep.rs"),
            ("crates/b/src/main.rs", "crates/a/src/hub.rs"),
            ("web/src/cart.ts", "web/src/lib/total.ts"),
            ("web/src/cart.ts", "web/src/util/index.ts"),
            ("app/checkout.py", "app/pricing.py"),
            ("app/checkout.py", "app/orders.py"),
            ("src/main/java/shop/Cart.java", "src/main/java/shop/tax/Rates.java"),
            ("app/Http/OrderController.php", "app/Models/Order.php"),
            ("cmd/shop/main.go", "tax/rate.go"),
            ("scripts/build.sh", "scripts/lib.sh"),
        ] {
            assert!(edges.contains(&want), "missing {want:?} in {edges:?}");
        }
        assert!(!edges.contains(&("cmd/shop/main.go", "tax/rate_test.go")), "Go test files are not the package");
        assert!(edges.contains(&("crates/a/src/sub/mod.rs", "crates/a/src/sub/deep.rs")));
        assert_eq!(edges.len(), 13, "{edges:?}");
        let _ = Import { spec: String::new(), line: 0 };
    }

    #[test]
    fn calls_prefer_this_file_then_imports_then_a_unique_name() {
        let rs = [
            rec("app/checkout.py", "from app.pricing import fee_for\ndef post(cart):\n    fee_for(cart)\n    helper()\n    total()\n    summarize()\ndef helper():\n    pass\n"),
            rec("app/pricing.py", "def fee_for(c):\n    return 1\ndef helper():\n    pass\n"),
            rec("app/stats.py", "def total():\n    return 0\n"),
            rec("app/a.py", "def summarize():\n    pass\n"),
            rec("app/b.py", "def summarize():\n    pass\n"),
            rec("tests/test_checkout.py", "from app.checkout import post\ndef test_post():\n    post(None)\n"),
        ];
        let g = build(&rs);
        let calls: Vec<(String, String, bool)> = g
            .calls
            .iter()
            .map(|c| {
                let from = c.from.map_or("<top>".to_owned(), |f| rs[f.file as usize].defs[f.def as usize].name.clone());
                let to = format!("{}:{}", rs[c.to.file as usize].path, rs[c.to.file as usize].defs[c.to.def as usize].name);
                (from, to, c.ambiguous)
            })
            .collect();
        let has = |f: &str, t: &str, amb: bool| calls.iter().any(|c| c.0 == f && c.1 == t && c.2 == amb);
        assert!(has("post", "app/pricing.py:fee_for", false), "{calls:?}");
        assert!(has("post", "app/checkout.py:helper", false), "the same file wins over pricing.helper");
        assert!(has("post", "app/stats.py:total", false), "unique in the repository");
        assert!(has("post", "app/a.py:summarize", true) && has("post", "app/b.py:summarize", true), "two candidates: ambiguous");
        assert!(has("test_post", "app/checkout.py:post", false));
        let deps = g.dependents(&rs, 1);
        assert_eq!(deps, HashSet::from([0]), "checkout imports and calls pricing");
        assert!(g.tested(&rs, 0) && !g.tested(&rs, 1));
        assert!(g.def_tested(&rs, 0, 0) && !g.def_tested(&rs, 0, 1));
    }
}
