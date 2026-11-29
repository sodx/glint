//! The code around a failure, in one or two lines an agent reads at the moment something broke:
//! who calls the function that threw (file:line of each call), and, when the failing line uses
//! one of that function's parameters, what each caller passes for it. Round 2 of the agent
//! benchmark (docs/benchmarks/mcp.md) showed agents act on what the failure report says and on
//! little else, so the call graph rides along with it instead of waiting to be asked for.
//!
//! Never waits long: the index is taken from memory or disk, or a build is started and awaited
//! for at most `wait`; with nothing ready by then the answer is empty and says it is pending.

use std::path::Path;
use std::time::{Duration, Instant};

use glint_protocol::Envelope;
use serde::Serialize;
use serde_json::Value;

use crate::graph::DefId;
use crate::index::{Cached, Index, checkout_of, index_for};
use crate::scan::DefKind;

/// Callers named at most; the rest are counted.
const CALLERS: usize = 3;
/// Call sites whose argument is shown at most.
const ORIGINS: usize = 2;
/// One line's limit in characters.
const LINE_MAX: usize = 240;
/// A source line quoted at most this long.
const QUOTE_MAX: usize = 90;

#[derive(Debug, Clone, Default, Serialize)]
pub struct FailureCode {
    /// At most two lines, ready to print: the callers ("Code: …"), then where the failing value
    /// came in when it is a parameter.
    pub lines: Vec<String>,
    /// The second line alone: what the failure report shows (the callers only in glint_last_error).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The index was still being built when the wait ran out.
    pub pending: bool,
}

/// The first frame that is the program's own code: (file, line).
fn app_frame(e: &Envelope) -> Option<(String, u32)> {
    let frames = e.payload.get("frames").and_then(Value::as_array);
    let f = frames.and_then(|fs| fs.iter().find(|f| f.get("vendor") != Some(&Value::Bool(true)) && f.get("file").is_some_and(Value::is_string)));
    match f {
        Some(f) => Some((f["file"].as_str()?.to_owned(), u32::try_from(f.get("line").and_then(Value::as_u64)?).ok()?)),
        None => Some((e.origin.file.clone()?, e.origin.line?)),
    }
}

/// The other frames of the stack as (file, line), to mark callers already on it.
fn stack(e: &Envelope) -> Vec<(String, u32)> {
    let Some(fs) = e.payload.get("frames").and_then(Value::as_array) else { return Vec::new() };
    fs.iter()
        .filter_map(|f| Some((f.get("file")?.as_str()?.to_owned(), u32::try_from(f.get("line")?.as_u64()?).ok()?)))
        .collect()
}

/// The code lines for failure `e`. `root` is a folder in the checkout when the caller knows it
/// (the agent's cwd); otherwise the checkout holding the failing file.
pub async fn at_failure(e: &Envelope, root: Option<&str>, wait: Duration) -> FailureCode {
    let Some((file, line)) = app_frame(e) else { return FailureCode::default() };
    let Some(checkout) = checkout_of(&file).or_else(|| root.and_then(checkout_of)) else { return FailureCode::default() };
    let deadline = Instant::now() + wait;
    let ix = loop {
        match index_for(checkout.clone(), e.project.clone(), false).await {
            Cached::Ready { index, .. } => break index,
            Cached::Building if Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(20)).await,
            Cached::Building => return FailureCode { pending: true, ..FailureCode::default() },
        }
    };
    let message = e.payload.get("message").and_then(Value::as_str).unwrap_or("");
    let lines = describe(&ix, &file, line, &stack(e), message);
    let origin = lines.iter().find(|l| !l.starts_with("Code: ")).cloned();
    FailureCode { lines, origin, pending: false }
}

/// Keeps the index of each checkout that programs fail in fresh, so the failure report finds it
/// ready: on every failure with a stack, the checkout of its first app frame is indexed (or
/// refreshed, at most every two seconds) in the background. Runs until the bus closes.
pub async fn warm(mut events: tokio::sync::broadcast::Receiver<std::sync::Arc<Envelope>>) {
    use tokio::sync::broadcast::error::RecvError;
    loop {
        let e = match events.recv().await {
            Ok(e) => e,
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return,
        };
        if !crate::runtime::is_failure(&e) || !e.payload.get("frames").is_some_and(Value::is_array) {
            continue;
        }
        // A container's or phone's paths are not this machine's to index (glint-server sets this).
        if e.meta.extra.get("glint_via").and_then(Value::as_str) == Some("remote") {
            continue;
        }
        let Some((file, _)) = app_frame(&e) else { continue };
        let Ok(Some(checkout)) = tokio::task::spawn_blocking(move || checkout_of(&file)).await else { continue };
        let _ = index_for(checkout, e.project.clone(), false).await;
    }
}

/// The lines for a failure at `file:line` with `stack` (all frames) and the error's `message`.
pub fn describe(ix: &Index, file: &str, line: u32, stack: &[(String, u32)], message: &str) -> Vec<String> {
    let Some(fi) = ix.lookup(file) else { return Vec::new() };
    let rec = &ix.records[fi];
    // The innermost function whose body holds the line.
    let Some((d, def)) = rec
        .defs
        .iter()
        .enumerate()
        .filter(|(_, x)| x.kind == DefKind::Function && x.line <= line && line <= x.end_line)
        .min_by_key(|(_, x)| x.end_line - x.line)
    else {
        return Vec::new();
    };
    let g = &ix.graph;
    let Some(edges) = g.callers.get(fi).and_then(|c| c.get(d)) else { return Vec::new() };
    if edges.is_empty() {
        return Vec::new();
    }
    // One entry per call site; the ones on the stack first, then by file.
    let on_stack = |path: &str, at: u32| stack.iter().any(|(f, l)| *l == at && ix.lookup(f).is_some_and(|i| ix.records[i].path == path));
    let mut sites: Vec<(String, u32, Option<String>, bool, bool)> = Vec::new();
    for &k in edges {
        let c = &g.calls[k as usize];
        let path = ix.records[c.from_file as usize].path.clone();
        if sites.iter().any(|s| s.0 == path && s.1 == c.line) {
            continue;
        }
        let who = c.from.map(|f: DefId| ix.records[f.file as usize].defs[f.def as usize].name.clone());
        let st = on_stack(&path, c.line);
        sites.push((path, c.line, who, st, c.ambiguous));
    }
    sites.sort_by(|a, b| b.3.cmp(&a.3).then(a.4.cmp(&b.4)).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));

    let named: Vec<String> = sites
        .iter()
        .take(CALLERS)
        .map(|(p, l, who, st, amb)| {
            let mut t = format!("{p}:{l}");
            if let Some(w) = who {
                t.push_str(&format!(" {w}"));
            }
            if *st {
                t.push_str(" (on the stack)");
            } else if *amb {
                t.push_str(" (maybe)");
            }
            t
        })
        .collect();
    let more = sites.len().saturating_sub(CALLERS);
    let mut first = format!(
        "Code: {} ({}:{}) is called from {}{}",
        def.name,
        rec.path,
        def.line,
        named.join(", "),
        if more > 0 { format!(", +{more} more (glint_callers symbol={})", def.name) } else { String::new() }
    );
    clip(&mut first);
    let mut out = vec![first];

    // Where the failing value came from: a parameter used on the failing line, and what the
    // callers pass in its place.
    let src = read_lines(&ix.root.join(&rec.path));
    let failing = src.get((line as usize).saturating_sub(1)).map(String::as_str).unwrap_or("");
    let params = params_of(&src, def.line);
    // The parameter the error message names ("month must be in 1..12") is the likeliest culprit;
    // then one the failing line dereferences or uses as a key (`RATES[currency]`, `u.region`,
    // `$customer['tier']`) rather than one it only passes along.
    let named = |p: &str| u8::from(use_of(message, p.trim_start_matches('$')).is_some());
    let best = params
        .iter()
        .enumerate()
        .filter_map(|(i, p)| use_of(failing, p).map(|w| ((named(p), w), i, p)))
        .max_by_key(|(w, i, _)| (*w, std::cmp::Reverse(*i)));
    if let Some((_, pos, name)) = best.map(|(w, i, p)| (w, i, p.clone())) {
        let mut origins = Vec::new();
        // The callers on the stack passed this value; others only could have.
        let on_stack = sites.iter().any(|s| s.3);
        for (p, l, ..) in sites.iter().filter(|s| !s.4 && (s.3 || !on_stack)).take(ORIGINS) {
            let text = read_lines(&ix.root.join(p));
            let Some(call) = text.get((*l as usize).saturating_sub(1)) else { continue };
            let shown = arg_at(call, &def.name, pos).unwrap_or_else(|| quote(call.trim()));
            origins.push(format!("{p}:{l} passes {shown}"));
        }
        if !origins.is_empty() {
            let mut second = format!("`{name}` came in as a parameter: {}", origins.join("; "));
            clip(&mut second);
            out.push(second);
        }
    }
    out
}

fn clip(s: &mut String) {
    if s.chars().count() > LINE_MAX {
        *s = format!("{}…", s.chars().take(LINE_MAX - 1).collect::<String>());
    }
}

fn quote(s: &str) -> String {
    let q: String = s.chars().take(QUOTE_MAX).collect();
    if s.chars().count() > QUOTE_MAX { format!("`{q}…`") } else { format!("`{q}`") }
}

fn read_lines(p: &Path) -> Vec<String> {
    // a source file of the index: small enough to read whole
    std::fs::read_to_string(p).map(|s| s.lines().map(str::to_owned).collect()).unwrap_or_default()
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// How `name` is used on `line` as a whole identifier: 2 when it is dereferenced or used as a
/// key (`name.x`, `name[`, `name->`, `[name]`), 1 for any other use, `None` when absent.
fn use_of(line: &str, name: &str) -> Option<u8> {
    if name.is_empty() {
        return None;
    }
    let (mut from, mut best) = (0, None);
    while let Some(i) = line[from..].find(name) {
        let s = from + i;
        let e = s + name.len();
        from = e;
        let before = line[..s].chars().next_back();
        // `.name` is a property, not the variable
        if before.is_some_and(|c| is_ident(c) || c == '.') || line[e..].chars().next().is_some_and(is_ident) {
            continue;
        }
        let after = line[e..].trim_start();
        let keyed = before == Some('[') && after.starts_with(']');
        let deref = after.starts_with('.') || after.starts_with('[') || after.starts_with("->") || after.starts_with("?.");
        best = best.max(Some(if keyed || deref { 2 } else { 1 }));
    }
    best
}

/// The parameter names of the definition starting at `line` (1-based), in order: the text
/// between the first `(` and its `)`, read over up to eight lines. `self`, `cls` and `this` are
/// left out, since the call site does not pass them in the parentheses.
fn params_of(src: &[String], line: u32) -> Vec<String> {
    let start = (line as usize).saturating_sub(1);
    let head: String = src.iter().skip(start).take(8).map(String::as_str).collect::<Vec<_>>().join("\n");
    let Some(open) = head.find('(') else { return Vec::new() };
    let Some(inner) = balanced(&head[open..]) else { return Vec::new() };
    split_args(&inner)
        .iter()
        .filter_map(|p| {
            // `int $x = 1`, `x: int = 1`, `*args`, `...rest`, `&mut x: T`
            let p = p.split('=').next().unwrap_or("").split(':').next().unwrap_or("");
            let ids: Vec<&str> = p.split(|c: char| !is_ident(c)).filter(|w| !w.is_empty()).collect();
            let name = ids.iter().find(|w| w.starts_with('$')).or_else(|| ids.last()).copied()?;
            (!matches!(name, "self" | "cls" | "this" | "mut")).then(|| name.to_owned())
        })
        .collect()
}

/// The text inside the parentheses that `s` starts with, minding nesting and quotes.
fn balanced(s: &str) -> Option<String> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' | '`' => quote = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(s[1..i].to_owned());
                }
            }
            _ => {}
        }
    }
    None
}

/// Top-level comma-separated parts of an argument list.
fn split_args(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth, mut quote) = (Vec::new(), String::new(), 0i32, None::<char>);
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' | '`' => {
                quote = Some(c);
                cur.push(c);
            }
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => out.push(std::mem::take(&mut cur).trim().to_owned()),
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_owned());
    }
    out
}

/// The `pos`-th argument of the call to `name` on `line`, quoted: `` `slug(row["cur"])` ``.
fn arg_at(line: &str, name: &str, pos: usize) -> Option<String> {
    let mut from = 0;
    while let Some(i) = line[from..].find(name) {
        let s = from + i;
        let e = s + name.len();
        from = e;
        if line[..s].chars().next_back().is_some_and(is_ident) {
            continue;
        }
        let rest = line[e..].trim_start();
        if !rest.starts_with('(') {
            continue;
        }
        let inner = balanced(rest)?;
        let args = split_args(&inner);
        return args.get(pos).map(|a| quote(a));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(s: &str) -> Vec<String> {
        s.lines().map(str::to_owned).collect()
    }

    #[test]
    fn parameters_in_several_languages() {
        assert_eq!(params_of(&src("def fee_for(self, amount, currency='eur'):"), 1), ["amount", "currency"]);
        assert_eq!(params_of(&src("function discount(array $customer, int $n = 2) {"), 1), ["$customer", "$n"]);
        assert_eq!(params_of(&src("export function taxFor(region: string,\n  total: number) {"), 1), ["region", "total"]);
        assert_eq!(params_of(&src("fn add(&mut self, x: &str) -> u32 {"), 1), ["x"]);
    }

    #[test]
    fn the_argument_a_caller_passes() {
        assert_eq!(arg_at("    fee = fee_for(amt, slug(row['cur']))", "fee_for", 1).as_deref(), Some("`slug(row['cur'])`"));
        assert_eq!(arg_at("const t = tax.taxFor(u.region, sum(items, 'a,b'))", "taxFor", 0).as_deref(), Some("`u.region`"));
        assert_eq!(arg_at("x = refee_for(1)", "fee_for", 0), None);
    }

    #[test]
    fn whole_words_only_and_keys_first() {
        assert_eq!(use_of("month must be in 1..12, not 0", "month"), Some(1));
        assert_eq!(use_of("return RATES[currency]", "currency"), Some(2));
        assert_eq!(use_of("return RATES[currency_code]", "currency"), None);
        assert_eq!(use_of("return order.currency", "currency"), None);
        assert_eq!(use_of("echo $customer['tier'];", "$customer"), Some(2));
        assert_eq!(use_of("return amount * RATES[currency]", "amount"), Some(1));
        assert_eq!(use_of("const b = zone.base + 1", "zone"), Some(2));
    }
}
