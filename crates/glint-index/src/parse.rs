//! Parsing one source file with tree-sitter: definitions (functions, methods, classes) with their
//! line span, references (calls, `new X`, type uses) with the function they sit in, and the file's
//! imports. Definitions and references come from each grammar's `tags.scm` (the same queries
//! GitHub's code navigation uses), plus small queries of our own for grammars that ship none
//! (Kotlin, Scala, Bash). Imports are read with one regex per language: tags queries do not cover
//! them, and an import line is a line.
//!
//! A language without a grammar here falls back to the regex scanner in `scan.rs`.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use tree_sitter::{Language, Parser, Query, QueryCursor, StreamingIterator};

use crate::scan::{Def, DefKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Grammar {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Tsx,
    Php,
    Go,
    Java,
    Kotlin,
    Scala,
    CSharp,
    C,
    Cpp,
    Ruby,
    Swift,
    Elixir,
    Lua,
    Bash,
}

pub const ALL: &[Grammar] = &[
    Grammar::Rust,
    Grammar::Python,
    Grammar::JavaScript,
    Grammar::TypeScript,
    Grammar::Tsx,
    Grammar::Php,
    Grammar::Go,
    Grammar::Java,
    Grammar::Kotlin,
    Grammar::Scala,
    Grammar::CSharp,
    Grammar::C,
    Grammar::Cpp,
    Grammar::Ruby,
    Grammar::Swift,
    Grammar::Elixir,
    Grammar::Lua,
    Grammar::Bash,
];

/// The grammar for a path, by extension.
pub fn grammar_of(path: &str) -> Option<Grammar> {
    let ext = path.rsplit_once('.')?.1;
    Some(match ext {
        "rs" => Grammar::Rust,
        "py" => Grammar::Python,
        "js" | "mjs" | "cjs" | "jsx" => Grammar::JavaScript,
        "ts" | "mts" | "cts" => Grammar::TypeScript,
        "tsx" => Grammar::Tsx,
        "php" => Grammar::Php,
        "go" => Grammar::Go,
        "java" => Grammar::Java,
        "kt" | "kts" => Grammar::Kotlin,
        "scala" | "sc" => Grammar::Scala,
        "cs" => Grammar::CSharp,
        "c" | "h" => Grammar::C,
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => Grammar::Cpp,
        "rb" => Grammar::Ruby,
        "swift" => Grammar::Swift,
        "ex" | "exs" => Grammar::Elixir,
        "lua" => Grammar::Lua,
        "sh" | "bash" => Grammar::Bash,
        _ => return None,
    })
}

const KOTLIN_TAGS: &str = r#"
(class_declaration name: (identifier) @name) @definition.class
(object_declaration name: (identifier) @name) @definition.class
(function_declaration name: (identifier) @name) @definition.function
(call_expression . (identifier) @name) @reference.call
(call_expression . (navigation_expression (identifier) @name .)) @reference.call
"#;

const SCALA_TAGS: &str = r#"
(class_definition name: (identifier) @name) @definition.class
(object_definition name: (identifier) @name) @definition.class
(trait_definition name: (identifier) @name) @definition.interface
(function_definition name: (identifier) @name) @definition.function
(function_declaration name: (identifier) @name) @definition.function
(call_expression function: (identifier) @name) @reference.call
(call_expression function: (field_expression field: (identifier) @name)) @reference.call
(instance_expression (type_identifier) @name) @reference.class
"#;

/// Calls the Rust tags miss: `Type::new()`, `module::f()`.
const RUST_EXTRA: &str = r#"
(call_expression function: (scoped_identifier name: (identifier) @name)) @reference.call
"#;

const BASH_TAGS: &str = r#"
(function_definition name: (word) @name) @definition.function
(command name: (command_name (word) @name)) @reference.call
"#;

/// The grammar, when this build has it (C#, Swift, Scala, Kotlin and Elixir are cargo features).
#[allow(unreachable_patterns)]
fn language(g: Grammar) -> Option<Language> {
    Some(match g {
        Grammar::Rust => tree_sitter_rust::LANGUAGE.into(),
        Grammar::Python => tree_sitter_python::LANGUAGE.into(),
        Grammar::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        Grammar::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Grammar::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
        Grammar::Php => tree_sitter_php::LANGUAGE_PHP.into(),
        Grammar::Go => tree_sitter_go::LANGUAGE.into(),
        Grammar::Java => tree_sitter_java::LANGUAGE.into(),
        #[cfg(feature = "lang-kotlin")]
        Grammar::Kotlin => tree_sitter_kotlin_ng::LANGUAGE.into(),
        #[cfg(feature = "lang-scala")]
        Grammar::Scala => tree_sitter_scala::LANGUAGE.into(),
        #[cfg(feature = "lang-csharp")]
        Grammar::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
        Grammar::C => tree_sitter_c::LANGUAGE.into(),
        Grammar::Cpp => tree_sitter_cpp::LANGUAGE.into(),
        Grammar::Ruby => tree_sitter_ruby::LANGUAGE.into(),
        #[cfg(feature = "lang-swift")]
        Grammar::Swift => tree_sitter_swift::LANGUAGE.into(),
        #[cfg(feature = "lang-elixir")]
        Grammar::Elixir => tree_sitter_elixir::LANGUAGE.into(),
        Grammar::Lua => tree_sitter_lua::LANGUAGE.into(),
        Grammar::Bash => tree_sitter_bash::LANGUAGE.into(),
        _ => return None,
    })
}

/// The tags queries to try, in order: a grammar's own, combined with its base language's where it
/// extends one (TypeScript extends JavaScript, C++ extends C).
#[allow(unreachable_patterns)]
fn tags(g: Grammar) -> Vec<String> {
    let js = tree_sitter_javascript::TAGS_QUERY;
    let ts = tree_sitter_typescript::TAGS_QUERY;
    match g {
        Grammar::Rust => vec![format!("{}\n{RUST_EXTRA}", tree_sitter_rust::TAGS_QUERY), tree_sitter_rust::TAGS_QUERY.into()],
        Grammar::Python => vec![tree_sitter_python::TAGS_QUERY.into()],
        Grammar::JavaScript => vec![js.into()],
        Grammar::TypeScript | Grammar::Tsx => vec![format!("{js}\n{ts}"), ts.into()],
        Grammar::Php => vec![tree_sitter_php::TAGS_QUERY.into()],
        Grammar::Go => vec![tree_sitter_go::TAGS_QUERY.into()],
        Grammar::Java => vec![tree_sitter_java::TAGS_QUERY.into()],
        Grammar::Kotlin => vec![KOTLIN_TAGS.into()],
        Grammar::Scala => vec![SCALA_TAGS.into()],
        #[cfg(feature = "lang-csharp")]
        Grammar::CSharp => vec![tree_sitter_c_sharp::TAGS_QUERY.into()],
        Grammar::C => vec![tree_sitter_c::TAGS_QUERY.into()],
        Grammar::Cpp => vec![format!("{}\n{}", tree_sitter_c::TAGS_QUERY, tree_sitter_cpp::TAGS_QUERY), tree_sitter_cpp::TAGS_QUERY.into()],
        Grammar::Ruby => vec![tree_sitter_ruby::TAGS_QUERY.into()],
        #[cfg(feature = "lang-swift")]
        Grammar::Swift => vec![tree_sitter_swift::TAGS_QUERY.into()],
        #[cfg(feature = "lang-elixir")]
        Grammar::Elixir => vec![tree_sitter_elixir::TAGS_QUERY.into()],
        Grammar::Lua => vec![tree_sitter_lua::TAGS_QUERY.into()],
        Grammar::Bash => vec![BASH_TAGS.into()],
        _ => Vec::new(),
    }
}

struct Compiled {
    language: Language,
    query: Query,
    name: u32,
    /// Capture index → its role.
    roles: HashMap<u32, Role>,
}

#[derive(Clone, Copy)]
enum Role {
    Def(DefKind),
    Ref(RefKind),
}

static COMPILED: LazyLock<HashMap<Grammar, Compiled>> = LazyLock::new(|| {
    let mut out = HashMap::new();
    for &g in ALL {
        let Some(language) = language(g) else { continue };
        let Some(query) = tags(g).into_iter().find_map(|src| match Query::new(&language, &src) {
            Ok(q) => Some(q),
            Err(e) => {
                tracing::debug!(?g, error = %e, "tags query did not compile; trying the next");
                None
            }
        }) else {
            tracing::warn!(?g, "no tags query compiles; this language falls back to the regex scanner");
            continue;
        };
        let mut name = None;
        let mut roles = HashMap::new();
        for (i, c) in query.capture_names().iter().enumerate() {
            let i = u32::try_from(i).unwrap_or(u32::MAX);
            let role = match *c {
                "name" => {
                    name = Some(i);
                    continue;
                }
                "definition.function" | "definition.method" | "definition.macro" => Role::Def(DefKind::Function),
                "definition.class" | "definition.interface" | "definition.module" | "definition.type" | "definition.enum" | "definition.object" => Role::Def(DefKind::Type),
                "reference.call" | "reference.send" => Role::Ref(RefKind::Call),
                "reference.class" => Role::Ref(RefKind::New),
                "reference.implementation" | "reference.interface" | "reference.type" | "reference.module" => Role::Ref(RefKind::Type),
                _ => continue,
            };
            roles.insert(i, role);
        }
        let Some(name) = name else { continue };
        out.insert(g, Compiled { language, query, name, roles });
    }
    out
});

/// Whether `g` parses with tree-sitter here (its grammar loaded and a tags query compiled).
pub fn supported(g: Grammar) -> bool {
    COMPILED.contains_key(&g)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefKind {
    /// `f()`, `obj.f()`, `f!()`.
    Call,
    /// `new X`, `X()` of a class.
    New,
    /// A type named in a signature, `impl X for`, `extends X`.
    Type,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ref {
    pub name: String,
    pub line: u32,
    pub kind: RefKind,
    /// The innermost function of this file the reference sits in (index into the file's defs).
    pub caller: Option<u32>,
    /// Called on a value (`x.f()`, `obj->f()`): resolves only near the caller, since `.map()` or
    /// `.get()` on a library type would otherwise land on any function of that name.
    #[serde(default)]
    pub member: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    /// As written: `./cart`, `app.pricing`, `crate::hub::Hub`, `App\Models\Order`.
    pub spec: String,
    pub line: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parsed {
    pub defs: Vec<Def>,
    pub refs: Vec<Ref>,
    pub imports: Vec<Import>,
    /// The package / namespace / module the file declares (Java, Kotlin, Scala, C#, PHP, Go, Elixir).
    pub package: Option<String>,
}

thread_local! {
    static PARSERS: std::cell::RefCell<HashMap<Grammar, Parser>> = std::cell::RefCell::new(HashMap::new());
}

/// Parses `text` with `g`'s grammar. `None` when the grammar is not available or parsing failed.
pub fn parse(g: Grammar, text: &str) -> Option<Parsed> {
    let c = COMPILED.get(&g)?;
    let tree = PARSERS.with(|p| {
        let mut p = p.borrow_mut();
        let parser = match p.entry(g) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let mut parser = Parser::new();
                parser.set_language(&c.language).ok()?;
                e.insert(parser)
            }
        };
        parser.parse(text, None)
    })?;
    let bytes = text.as_bytes();
    // (def, byte span) and (ref, byte position) before callers are known
    let mut defs: Vec<(Def, usize, usize)> = Vec::new();
    let mut refs: Vec<(String, u32, RefKind, usize, bool)> = Vec::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&c.query, tree.root_node(), bytes);
    while let Some(m) = matches.next() {
        let Some(name) = m.captures.iter().find(|x| x.index == c.name).map(|x| x.node) else { continue };
        let Some((role, node)) = m.captures.iter().find_map(|x| c.roles.get(&x.index).map(|r| (*r, x.node))) else { continue };
        let Ok(text) = name.utf8_text(bytes) else { continue };
        let text = text.trim();
        if text.is_empty() || text.len() > 200 {
            continue;
        }
        let line = u32::try_from(name.start_position().row + 1).unwrap_or(u32::MAX);
        match role {
            Role::Def(kind) => {
                let end_line = u32::try_from(node.end_position().row + 1).unwrap_or(u32::MAX);
                defs.push((Def { name: text.to_owned(), line, end_line, kind }, node.start_byte(), node.end_byte()));
            }
            Role::Ref(kind) => {
                let member = name.parent().is_some_and(|p| {
                    let k = p.kind();
                    // a macro (`json!`, `vec!`) is never one of our functions either
                    k.contains("field") || k.contains("member") || k.contains("attribute") || k.contains("navigation") || k.contains("selector") || k == "macro_invocation"
                });
                refs.push((text.to_owned(), line, kind, name.start_byte(), member));
            }
        }
    }
    defs.sort_by(|a, b| a.0.line.cmp(&b.0.line).then(a.0.name.cmp(&b.0.name)));
    defs.dedup_by(|a, b| a.0.line == b.0.line && a.0.name == b.0.name);
    let refs = refs
        .into_iter()
        .map(|(name, line, kind, at, member)| {
            // the smallest function span holding the reference
            let caller = defs
                .iter()
                .enumerate()
                .filter(|(_, (d, s, e))| d.kind == DefKind::Function && *s <= at && at < *e)
                .min_by_key(|(_, (_, s, e))| e - s)
                .and_then(|(i, _)| u32::try_from(i).ok());
            Ref { name, line, kind, caller, member }
        })
        .collect();
    let (imports, package) = imports(g, text);
    Some(Parsed { defs: defs.into_iter().map(|d| d.0).collect(), refs, imports, package })
}

macro_rules! res {
    ($($s:expr),* $(,)?) => { LazyLock::new(|| vec![$(Regex::new($s).expect("import regex")),*]) };
}
type Regexes = LazyLock<Vec<Regex>>;

static PY_IMPORTS: Regexes = res![r"(?m)^[ \t]*from[ \t]+([.\w]+)[ \t]+import[ \t]+\(?([\w, \t]+)", r"(?m)^[ \t]*import[ \t]+([\w.]+(?:[ \t]*,[ \t]*[\w.]+)*)"];
static JS_IMPORTS: Regexes = res![
    r#"(?m)^[ \t]*(?:import|export)\b[^'";]*?\bfrom[ \t]*['"]([^'"]+)['"]"#,
    r#"(?m)^[ \t]*import[ \t]*['"]([^'"]+)['"]"#,
    r#"\brequire\(\s*['"]([^'"]+)['"]\s*\)"#,
    r#"\bimport\(\s*['"]([^'"]+)['"]\s*\)"#,
];
static RUST_IMPORTS: Regexes = res![r"(?m)^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+(\w+)[ \t]*;", r"(?m)^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?use[ \t]+([\w:]+)"];
static GO_IMPORTS: Regexes = res![r#"(?m)^[ \t]*import[ \t]+(?:\w+[ \t]+)?"([^"]+)""#, r#"(?m)^[ \t]+(?:[\w.]+[ \t]+)?"([^"]+)"[ \t]*$"#];
static PHP_IMPORTS: Regexes = res![r"(?m)^[ \t]*use[ \t]+(?:function[ \t]+|const[ \t]+)?\\?([\w\\]+)", r#"\b(?:require|include)(?:_once)?[ \t(]*(?:__DIR__[ \t]*\.[ \t]*)?['"]([^'"]+)['"]"#];
static JVM_IMPORTS: Regexes = res![r"(?m)^[ \t]*import[ \t]+(?:static[ \t]+)?([\w.]+(?:\.\*)?)"];
static CS_IMPORTS: Regexes = res![r"(?m)^[ \t]*(?:global[ \t]+)?using[ \t]+(?:static[ \t]+)?([\w.]+)[ \t]*;"];
static C_IMPORTS: Regexes = res![r#"(?m)^[ \t]*#[ \t]*include[ \t]*"([^"]+)""#];
static RUBY_IMPORTS: Regexes = res![r#"(?m)^[ \t]*require_relative[ \t(]*['"]([^'"]+)['"]"#, r#"(?m)^[ \t]*require[ \t(]*['"]([^'"]+)['"]"#];
static EX_IMPORTS: Regexes = res![r"(?m)^[ \t]*(?:alias|import|use|require)[ \t]+([A-Z][\w.]*)"];
static LUA_IMPORTS: Regexes = res![r#"\brequire[ \t(]*['"]([^'"]+)['"]"#];
static SH_IMPORTS: Regexes = res![r"(?m)^[ \t]*(?:source|\.)[ \t]+([^;\n]+?)[ \t]*(?:;|$)"];
static PACKAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^[ \t]*(?:package|namespace)[ \t]+([\w.\\]+)").expect("package regex"));
static DEFMODULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^[ \t]*defmodule[ \t]+([A-Z][\w.]*)").expect("defmodule regex"));

/// The file's imports as written, and the package it declares.
fn imports(g: Grammar, text: &str) -> (Vec<Import>, Option<String>) {
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let line_of = |at: usize| u32::try_from(starts.partition_point(|&s| s <= at)).unwrap_or(u32::MAX);
    let set: &[Regex] = match g {
        Grammar::Python => &PY_IMPORTS,
        Grammar::JavaScript | Grammar::TypeScript | Grammar::Tsx => &JS_IMPORTS,
        Grammar::Rust => &RUST_IMPORTS,
        Grammar::Go => &GO_IMPORTS,
        Grammar::Php => &PHP_IMPORTS,
        Grammar::Java | Grammar::Kotlin | Grammar::Scala => &JVM_IMPORTS,
        Grammar::CSharp => &CS_IMPORTS,
        Grammar::C | Grammar::Cpp => &C_IMPORTS,
        Grammar::Ruby => &RUBY_IMPORTS,
        Grammar::Elixir => &EX_IMPORTS,
        Grammar::Lua => &LUA_IMPORTS,
        Grammar::Bash => &SH_IMPORTS,
        Grammar::Swift => &[],
    };
    let mut out = Vec::new();
    for (k, re) in set.iter().enumerate() {
        // Go's second pattern is a line inside `import ( … )`: only count it inside such a block
        if g == Grammar::Go && k == 1 && !text.contains("import (") {
            continue;
        }
        for c in re.captures_iter(text) {
            let m = c.get(1).expect("group 1");
            let line = line_of(m.start());
            match g {
                // `from a.b import c, d` names modules a.b.c and a.b.d too (or names in a.b)
                Grammar::Python if k == 0 => {
                    let base = m.as_str();
                    out.push(Import { spec: base.to_owned(), line });
                    for n in c.get(2).map_or("", |x| x.as_str()).split(',').map(str::trim).filter(|n| !n.is_empty() && *n != "*") {
                        let n = n.split_whitespace().next().unwrap_or(n);
                        let sep = if base.ends_with('.') { "" } else { "." };
                        out.push(Import { spec: format!("{base}{sep}{n}"), line });
                    }
                }
                Grammar::Python => {
                    for n in m.as_str().split(',').map(str::trim) {
                        out.push(Import { spec: n.split_whitespace().next().unwrap_or(n).to_owned(), line });
                    }
                }
                Grammar::Rust if k == 0 => out.push(Import { spec: format!("mod {}", m.as_str()), line }),
                _ => out.push(Import { spec: m.as_str().to_owned(), line }),
            }
        }
    }
    out.dedup();
    let package = match g {
        Grammar::Java | Grammar::Kotlin | Grammar::Scala | Grammar::CSharp | Grammar::Php | Grammar::Go => {
            PACKAGE.captures(text).and_then(|c| c.get(1)).map(|m| m.as_str().trim_end_matches(';').to_owned())
        }
        Grammar::Elixir => DEFMODULE.captures(text).and_then(|c| c.get(1)).map(|m| m.as_str().to_owned()),
        _ => None,
    };
    (out, package)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(p: &Parsed) -> Vec<&str> {
        p.defs.iter().map(|d| d.name.as_str()).collect()
    }

    fn calls(p: &Parsed) -> Vec<(String, Option<&str>)> {
        p.refs.iter().filter(|r| r.kind != RefKind::Type).map(|r| (r.name.clone(), r.caller.map(|i| p.defs[i as usize].name.as_str()))).collect()
    }

    #[test]
    fn every_grammar_loads_and_its_query_compiles() {
        let missing: Vec<_> = ALL.iter().filter(|g| language(**g).is_some() && !supported(**g)).collect();
        assert!(missing.is_empty(), "no tree-sitter for {missing:?}");
    }

    #[test]
    fn definitions_calls_and_callers() {
        let p = parse(Grammar::Python, "from app.tax import rate\nclass Pricing:\n    def fee_for(self, r):\n        return rate(r) + helper()\n\ndef helper():\n    pass\n").unwrap();
        assert_eq!(names(&p), ["Pricing", "fee_for", "helper"]);
        assert_eq!(p.defs[1].end_line, 4);
        assert!(calls(&p).contains(&("rate".into(), Some("fee_for"))), "{:?}", calls(&p));
        assert_eq!(p.imports.iter().map(|i| i.spec.as_str()).collect::<Vec<_>>(), ["app.tax", "app.tax.rate"]);

        let p = parse(Grammar::Rust, "mod hub;\nuse crate::hub::Hub;\npub fn run() { let h = Hub::new(); h.submit(); start!(); }\n").unwrap();
        assert_eq!(names(&p), ["hub", "run"], "`mod hub;` is a module definition");
        let c = calls(&p);
        assert!(c.contains(&("new".into(), Some("run"))) && c.contains(&("submit".into(), Some("run"))), "{c:?}");
        assert_eq!(p.imports.iter().map(|i| i.spec.as_str()).collect::<Vec<_>>(), ["mod hub", "crate::hub::Hub"]);

        let p = parse(Grammar::TypeScript, "import { total } from './cart';\nexport function render(x: number): string { return total(x).toFixed(2); }\nclass View { draw() { render(1); } }\n").unwrap();
        assert_eq!(names(&p), ["render", "View", "draw"]);
        assert!(calls(&p).contains(&("total".into(), Some("render"))), "{:?}", calls(&p));
        assert!(calls(&p).contains(&("render".into(), Some("draw"))), "{:?}", calls(&p));
        assert_eq!(p.imports[0].spec, "./cart");

        let p = parse(Grammar::Go, "package shop\n\nimport (\n\t\"fmt\"\n\t\"example.com/shop/tax\"\n)\n\nfunc Total() int { return tax.Rate() + helper() }\nfunc helper() int { fmt.Println(); return 1 }\n").unwrap();
        assert_eq!(names(&p), ["Total", "helper"]);
        assert!(calls(&p).contains(&("Rate".into(), Some("Total"))), "{:?}", calls(&p));
        assert_eq!(p.package.as_deref(), Some("shop"));
        assert_eq!(p.imports.iter().map(|i| i.spec.as_str()).collect::<Vec<_>>(), ["fmt", "example.com/shop/tax"]);

        let p = parse(Grammar::Php, "<?php\nnamespace App\\Http;\nuse App\\Models\\Order;\nclass OrderController {\n  public function store($r) { return Order::create($r); }\n}\n").unwrap();
        assert!(names(&p).ends_with(&["OrderController", "store"]), "{:?}", names(&p));
        assert_eq!(p.package.as_deref(), Some("App\\Http"));
        assert_eq!(p.imports[0].spec, "App\\Models\\Order");

        if !supported(Grammar::Kotlin) || !supported(Grammar::Scala) {
            return; // built without the extra languages
        }
        let p = parse(Grammar::Kotlin, "package shop\nimport shop.tax.Rates\nclass Cart { fun total(): Int { return Rates.rate() + sum(1) } }\nfun sum(x: Int) = x\n").unwrap();
        assert_eq!(names(&p), ["Cart", "total", "sum"]);
        assert!(calls(&p).contains(&("sum".into(), Some("total"))), "{:?}", calls(&p));
        assert!(calls(&p).contains(&("rate".into(), Some("total"))), "{:?}", calls(&p));

        let p = parse(Grammar::Scala, "package shop\nobject Cart { def total(): Int = sum(1) + Tax.rate()\n def sum(x: Int) = x }\n").unwrap();
        assert_eq!(names(&p), ["Cart", "total", "sum"]);
        assert!(calls(&p).contains(&("sum".into(), Some("total"))), "{:?}", calls(&p));

        let p = parse(Grammar::Bash, "source ./lib.sh\nbuild() {\n  compile_all\n}\nbuild\n").unwrap();
        assert_eq!(names(&p), ["build"]);
        assert!(calls(&p).contains(&("compile_all".into(), Some("build"))));
        assert!(calls(&p).contains(&("build".into(), None)), "top-level call");
        assert_eq!(p.imports[0].spec, "./lib.sh");
    }

    #[test]
    fn the_other_grammars_find_definitions() {
        let cases: &[(Grammar, &str, &[&str])] = &[
            (Grammar::JavaScript, "function a() { b(); }\nconst b = () => 1;\n", &["a", "b"]),
            (Grammar::Tsx, "export function App() { return <div onClick={() => go()} />; }\n", &["App"]),
            (Grammar::Java, "package a;\nclass Cart { int total() { return sum(); } int sum() { return 1; } }\n", &["Cart", "total", "sum"]),
            (Grammar::CSharp, "namespace Shop { class Cart { int Total() { return Sum(); } int Sum() => 1; } }\n", &["Cart", "Total", "Sum"]),
            (Grammar::C, "#include \"tax.h\"\nint total(void) { return rate(); }\n", &["total"]),
            (Grammar::Cpp, "class Cart { public: int total(); };\nint helper() { return 1; }\n", &["Cart", "helper"]),
            (Grammar::Ruby, "class Cart\n  def total\n    sum\n  end\nend\n", &["Cart", "total"]),
            (Grammar::Swift, "class Cart { func total() -> Int { return sum() } }\nfunc sum() -> Int { 1 }\n", &["Cart", "total", "sum"]),
            (Grammar::Elixir, "defmodule Shop.Cart do\n  def total(x), do: sum(x)\n  defp sum(x), do: x\nend\n", &["Shop.Cart", "total", "sum"]),
            (Grammar::Lua, "local function total() return sum() end\nfunction sum() return 1 end\n", &["total", "sum"]),
        ];
        for (g, src, want) in cases {
            if language(*g).is_none() {
                continue;
            }
            let p = parse(*g, src).unwrap_or_else(|| panic!("{g:?} did not parse"));
            for w in *want {
                assert!(names(&p).contains(w), "{g:?}: {w} not in {:?}", names(&p));
            }
        }
    }
}
