//! Walking the graph: one file's imports, dependents and functions with their callers and
//! callees, or one symbol's callers and callees a few hops deep. Each step carries the runtime
//! failures Glint saw in that function, so a call path shows where it actually broke.

use std::collections::{HashMap, HashSet, VecDeque};

use glint_core::Hub;
use serde::{Deserialize, Serialize};

use crate::graph::{Call, DefId};
use crate::index::Index;
use crate::runtime::FileRuntime;
use crate::scan::DefKind;
use crate::{Request, evidence};

/// Links listed per direction at most.
const MAX_LINKS: usize = 40;
/// Files listed per import direction at most.
const MAX_FILES: usize = 60;
const MAX_DEPTH: usize = 3;
const MAX_MATCHES: usize = 8;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GraphRequest {
    pub project: String,
    pub root: Option<String>,
    /// A file (relative path) for its imports, dependents and functions.
    pub file: Option<String>,
    /// A function or class name (`fee_for`, `Pricing.fee_for`, `Hub::submit`) for its callers and
    /// callees; with `file`, only that file's definition.
    pub symbol: Option<String>,
    /// Hops from the symbol, 1–3 (default 1).
    pub depth: Option<usize>,
}

/// One end of a call: a function (or a file's top level when `name` is absent).
#[derive(Debug, Clone, Serialize)]
pub struct Link {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub file: String,
    /// The definition's line (the call's line for a top-level caller).
    pub line: u32,
    /// Where the call is written.
    pub at: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ambiguous: bool,
    /// Runtime failures in that function.
    #[serde(skip_serializing_if = "is_zero")]
    pub failures: u32,
    /// Hops from the symbol asked about (symbol walks only).
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub depth: usize,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Serialize)]
pub struct FnNode {
    pub name: String,
    pub line: u32,
    pub end_line: u32,
    pub kind: &'static str,
    pub failures: u32,
    pub tested: Option<bool>,
    pub callers: Vec<Link>,
    pub callees: Vec<Link>,
    /// Callers that failed at runtime themselves.
    pub failing_callers: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileGraph {
    pub path: String,
    /// `tree-sitter` or `regex` (no calls or imports then).
    pub parser: &'static str,
    pub imports: Vec<String>,
    pub imported_by: Vec<String>,
    pub functions: Vec<FnNode>,
    /// Calls from the file's top level (scripts, module bodies).
    pub top_level: Vec<Link>,
    pub failures: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct SymbolMatch {
    pub name: String,
    pub file: String,
    pub line: u32,
    pub failures: u32,
    pub callers: Vec<Link>,
    pub callees: Vec<Link>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphAnswer {
    pub project: String,
    pub root: Option<String>,
    pub root_from: String,
    pub pending: bool,
    pub stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<FileGraph>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<Vec<SymbolMatch>>,
    /// Why there is no answer (no checkout, no such file or symbol).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// `Pricing.fee_for`, `Hub::submit`, `App\Order->store` → the last segment.
fn short(name: &str) -> &str {
    let cut = [".", "::", "\\", "->", "#"].iter().filter_map(|sep| name.rfind(sep).map(|i| i + sep.len())).max().unwrap_or(0);
    &name[cut..]
}

struct Ctx<'a> {
    ix: &'a Index,
    rt: &'a HashMap<String, FileRuntime>,
}

impl Ctx<'_> {
    fn def_name(&self, d: DefId) -> &str {
        &self.ix.records[d.file as usize].defs[d.def as usize].name
    }

    fn path(&self, file: u32) -> &str {
        &self.ix.records[file as usize].path
    }

    fn failures(&self, d: DefId) -> u32 {
        self.rt.get(self.path(d.file)).and_then(|r| r.functions.get(self.def_name(d))).copied().unwrap_or(0)
    }

    fn link_from(&self, c: &Call) -> Link {
        match c.from {
            Some(f) => Link {
                name: Some(self.def_name(f).to_owned()),
                file: self.path(f.file).to_owned(),
                line: self.ix.records[f.file as usize].defs[f.def as usize].line,
                at: c.line,
                ambiguous: c.ambiguous,
                failures: self.failures(f),
                depth: 0,
            },
            None => Link { name: None, file: self.path(c.from_file).to_owned(), line: c.line, at: c.line, ambiguous: c.ambiguous, failures: 0, depth: 0 },
        }
    }

    fn link_to(&self, c: &Call) -> Link {
        Link {
            name: Some(self.def_name(c.to).to_owned()),
            file: self.path(c.to.file).to_owned(),
            line: self.ix.records[c.to.file as usize].defs[c.to.def as usize].line,
            at: c.line,
            ambiguous: c.ambiguous,
            failures: self.failures(c.to),
            depth: 0,
        }
    }

    fn file(&self, i: usize) -> FileGraph {
        let r = &self.ix.records[i];
        let g = &self.ix.graph;
        let f = &self.ix.files[i];
        let list = |ks: &[u32], pick: fn(&(u32, u32)) -> u32| {
            let mut v: Vec<String> = ks.iter().map(|&k| self.path(pick(&g.imports[k as usize])).to_owned()).collect();
            v.sort();
            v.truncate(MAX_FILES);
            v
        };
        let functions = r
            .defs
            .iter()
            .enumerate()
            .map(|(d, def)| {
                let id = DefId { file: u32::try_from(i).unwrap_or(u32::MAX), def: u32::try_from(d).unwrap_or(u32::MAX) };
                let mut callers: Vec<Link> = g.callers[i][d].iter().map(|&k| self.link_from(&g.calls[k as usize])).collect();
                callers.sort_by(|a, b| b.failures.cmp(&a.failures).then(a.file.cmp(&b.file)).then(a.line.cmp(&b.line)));
                callers.truncate(MAX_LINKS);
                let mut callees: Vec<Link> = g.callees[i][d].iter().map(|&k| self.link_to(&g.calls[k as usize])).collect();
                callees.sort_by_key(|l| l.at);
                callees.truncate(MAX_LINKS);
                FnNode {
                    name: def.name.clone(),
                    line: def.line,
                    end_line: def.end_line,
                    kind: if def.kind == DefKind::Function { "function" } else { "type" },
                    failures: self.failures(id),
                    tested: f.def_tested.get(d).copied().flatten(),
                    failing_callers: u32::try_from(callers.iter().filter(|c| c.failures > 0).count()).unwrap_or(0),
                    callers,
                    callees,
                }
            })
            .collect();
        let top_level = r.refs.iter().filter(|x| x.caller.is_none()).count();
        let top_level: Vec<Link> = if top_level == 0 {
            Vec::new()
        } else {
            g.calls.iter().filter(|c| c.from_file as usize == i && c.from.is_none()).take(MAX_LINKS).map(|c| self.link_to(c)).collect()
        };
        FileGraph {
            path: r.path.clone(),
            parser: if r.grammar.is_some() { "tree-sitter" } else { "regex" },
            imports: list(&g.imports_of[i], |e| e.1),
            imported_by: list(&g.imported_by[i], |e| e.0),
            functions,
            top_level,
            failures: self.rt.get(&r.path).map_or(0, |x| x.failures),
        }
    }

    /// Callers (`up`) or callees of `start`, breadth first, to `depth` hops.
    fn walk(&self, start: DefId, depth: usize, up: bool) -> Vec<Link> {
        let g = &self.ix.graph;
        let mut out = Vec::new();
        let mut seen: HashSet<(u32, u32)> = HashSet::from([(start.file, start.def)]);
        let mut q: VecDeque<(DefId, usize)> = VecDeque::from([(start, 0)]);
        while let Some((d, n)) = q.pop_front() {
            if n >= depth {
                continue;
            }
            let edges = if up { &g.callers[d.file as usize][d.def as usize] } else { &g.callees[d.file as usize][d.def as usize] };
            for &k in edges {
                let c = &g.calls[k as usize];
                let (mut link, next) = if up { (self.link_from(c), c.from) } else { (self.link_to(c), Some(c.to)) };
                if let Some(nx) = next {
                    if !seen.insert((nx.file, nx.def)) {
                        continue;
                    }
                    q.push_back((nx, n + 1));
                }
                link.depth = n + 1;
                out.push(link);
                if out.len() >= MAX_LINKS {
                    return out;
                }
            }
        }
        out
    }
}

/// The graph around a file or a symbol of `req.project`.
pub async fn graph(hub: &Hub, req: &GraphRequest) -> Result<GraphAnswer, String> {
    let project = req.project.trim();
    if project.is_empty() || project == "*" {
        return Err("the call graph is per project: name one".into());
    }
    let r = Request { project: project.to_owned(), root: req.root.clone(), ..Request::default() };
    let ev = evidence(hub, project, &r).await?;
    let mut a = GraphAnswer {
        project: project.to_owned(),
        root: ev.root.as_ref().map(|r| r.display().to_string()),
        root_from: ev.root_from.clone(),
        pending: ev.pending,
        stale: ev.stale,
        file: None,
        symbol: None,
        note: None,
    };
    let Some(ix) = ev.ix.as_deref() else {
        a.note = Some(if ev.pending { "indexing the checkout; ask again in a moment".into() } else { format!("no checkout of {project} on this machine ({})", ev.root_from) });
        return Ok(a);
    };
    let cx = Ctx { ix, rt: &ev.rt };
    let file = req.file.as_deref().map(|f| f.trim().trim_start_matches("./")).filter(|f| !f.is_empty());
    let fi = match file {
        Some(f) => match ix.position(f).or_else(|| ix.lookup(f)) {
            Some(i) => Some(i),
            None => {
                a.note = Some(format!("{f} is not a source file of this checkout"));
                return Ok(a);
            }
        },
        None => None,
    };
    match req.symbol.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(sym) => {
            let name = short(sym);
            let depth = req.depth.unwrap_or(1).clamp(1, MAX_DEPTH);
            let mut matches = Vec::new();
            for (i, r) in ix.records.iter().enumerate() {
                if fi.is_some_and(|f| f != i) {
                    continue;
                }
                for (d, def) in r.defs.iter().enumerate() {
                    if def.name != name && def.name != sym {
                        continue;
                    }
                    let id = DefId { file: u32::try_from(i).unwrap_or(u32::MAX), def: u32::try_from(d).unwrap_or(u32::MAX) };
                    matches.push(SymbolMatch { name: def.name.clone(), file: r.path.clone(), line: def.line, failures: cx.failures(id), callers: cx.walk(id, depth, true), callees: cx.walk(id, depth, false) });
                }
            }
            // the definitions with the most going on first; tests last
            matches.sort_by_key(|m| (ix.position(&m.file).is_some_and(|i| ix.records[i].is_test), std::cmp::Reverse(m.callers.len() + m.callees.len())));
            matches.truncate(MAX_MATCHES);
            if matches.is_empty() {
                a.note = Some(format!("no definition named {name}"));
            }
            a.symbol = Some(matches);
        }
        None => match fi {
            Some(i) => a.file = Some(cx.file(i)),
            None => a.note = Some("give file=<path> or symbol=<name>".into()),
        },
    }
    Ok(a)
}

fn link_text(l: &Link) -> String {
    let who = l.name.as_deref().unwrap_or("<top level>");
    let mut t = format!("{who} {}:{}", l.file, l.line);
    if l.failures > 0 {
        t.push_str(&format!(" [failed {}×]", l.failures));
    }
    if l.ambiguous {
        t.push_str(" (one of several with this name)");
    }
    t
}

fn files_line(label: &str, v: &[String]) -> String {
    if v.is_empty() {
        return format!("{label}: none\n");
    }
    let shown: Vec<&str> = v.iter().take(12).map(String::as_str).collect();
    let more = if v.len() > 12 { format!(" (+{} more)", v.len() - 12) } else { String::new() };
    format!("{label} ({}): {}{more}\n", v.len(), shown.join(", "))
}

/// The answer as compact text (MCP `glint_callers`).
pub fn render(a: &GraphAnswer) -> String {
    let mut t = String::new();
    if a.stale {
        t.push_str("(the last saved index; checking it against the files in the background)\n");
    }
    if let Some(n) = &a.note {
        t.push_str(n);
        t.push('\n');
    }
    if let Some(f) = &a.file {
        t.push_str(&format!("{} ({}{})\n", f.path, f.parser, if f.failures > 0 { format!(", {} runtime failures", f.failures) } else { String::new() }));
        t.push_str(&files_line("Imports", &f.imports));
        t.push_str(&files_line("Imported by", &f.imported_by));
        let mut fns: Vec<&FnNode> = f.functions.iter().filter(|x| x.kind == "function").collect();
        fns.sort_by(|a, b| b.failures.cmp(&a.failures).then(b.failing_callers.cmp(&a.failing_callers)).then(b.callers.len().cmp(&a.callers.len())));
        if !fns.is_empty() {
            t.push_str("Functions (← callers · → callees):\n");
        }
        for x in fns.iter().take(25) {
            let callers: Vec<String> = x.callers.iter().take(4).map(|l| l.name.clone().unwrap_or_else(|| "<top>".into())).collect();
            let callees: Vec<String> = x.callees.iter().take(4).map(|l| l.name.clone().unwrap_or_default()).collect();
            let mut line = format!("  {}:{}", x.name, x.line);
            if x.failures > 0 {
                line.push_str(&format!(" failed {}×", x.failures));
            }
            line.push_str(&format!(" ← {}{}", x.callers.len(), if callers.is_empty() { String::new() } else { format!(" ({})", callers.join(", ")) }));
            line.push_str(&format!(" · → {}{}", x.callees.len(), if callees.is_empty() { String::new() } else { format!(" ({})", callees.join(", ")) }));
            if x.failing_callers > 0 {
                line.push_str(&format!(" · called by {} that failed", plural_fn(x.failing_callers)));
            }
            t.push_str(&line);
            t.push('\n');
        }
        if fns.len() > 25 {
            t.push_str(&format!("  … {} more functions\n", fns.len() - 25));
        }
    }
    if let Some(ms) = &a.symbol {
        for m in ms.iter().take(FULL_MATCHES) {
            t.push_str(&format!("{} {}:{}{}\n", m.name, m.file, m.line, if m.failures > 0 { format!(" failed {}×", m.failures) } else { String::new() }));
            t.push_str(&format!("  Callers ({}):\n", m.callers.len()));
            links_text(&mut t, &m.callers);
            t.push_str(&format!("  Callees ({}):\n", m.callees.len()));
            links_text(&mut t, &m.callees);
        }
        if ms.len() > FULL_MATCHES {
            t.push_str(&format!("{} more definitions with this name (pass file=<path> for one of them):\n", ms.len() - FULL_MATCHES));
            for m in &ms[FULL_MATCHES..] {
                t.push_str(&format!(
                    "  {} {}:{}{} ← {} · → {}\n",
                    m.name,
                    m.file,
                    m.line,
                    if m.failures > 0 { format!(" failed {}×", m.failures) } else { String::new() },
                    m.callers.len(),
                    m.callees.len()
                ));
            }
        }
    }
    t
}

/// Definitions of a symbol shown with their callers and callees; the rest get one line each.
/// A name such as `main` or `new` matches many definitions, and listing every one in full cost an
/// agent thousands of tokens (docs/benchmarks/mcp.md).
const FULL_MATCHES: usize = 3;

/// One line per link, except that the candidates of an ambiguous call (the same name at the same
/// depth, several definitions) share one line: `exit ×2 (ambiguous): a.rs:88, b.rs:95`.
fn links_text(t: &mut String, links: &[Link]) {
    let mut done = vec![false; links.len()];
    for (i, l) in links.iter().enumerate() {
        if done[i] {
            continue;
        }
        let indent = "  ".repeat(l.depth.saturating_sub(1));
        let same: Vec<usize> = if l.ambiguous {
            (i..links.len()).filter(|&j| !done[j] && links[j].ambiguous && links[j].depth == l.depth && links[j].name == l.name).collect()
        } else {
            vec![i]
        };
        for &j in &same {
            done[j] = true;
        }
        if same.len() < 2 {
            t.push_str(&format!("    {indent}{}\n", link_text(l)));
            continue;
        }
        let failed: u32 = same.iter().map(|&j| links[j].failures).sum();
        let at: Vec<String> = same.iter().take(3).map(|&j| format!("{}:{}", links[j].file, links[j].line)).collect();
        let more = if same.len() > 3 { format!(", +{} more", same.len() - 3) } else { String::new() };
        t.push_str(&format!(
            "    {indent}{} ×{} (ambiguous){}: {}{more}\n",
            l.name.as_deref().unwrap_or("<top level>"),
            same.len(),
            if failed > 0 { format!(" [failed {failed}×]") } else { String::new() },
            at.join(", ")
        ));
    }
}

fn plural_fn(n: u32) -> String {
    if n == 1 { "1 function".into() } else { format!("{n} functions") }
}
