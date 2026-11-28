use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use glint_core::{Hub, HubConfig};
use glint_protocol::{BodyFormat, parse_body};
use glint_store_sqlite::SqliteStore;
use serde_json::json;

use super::*;

async fn put(hub: &Hub, body: String) {
    let inc = parse_body(body.as_bytes(), BodyFormat::Json).unwrap().into_iter().map(Result::unwrap).collect();
    let events = hub.normalise(inc);
    hub.submit(events).await.unwrap();
}

/// A small checkout: pricing fails, checkout calls it and is tested, orders is plain.
fn repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glint-fragile-{}-{name}", std::process::id())).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    for (p, t) in [
        ("app/pricing.py", "RATES = {}\n\nclass Pricing:\n    def fee_for(self, region):\n        return RATES[region]\n\n    def discount(self, cart):\n        return 0\n"),
        ("app/checkout.py", "from app.pricing import Pricing\n\ndef post_checkout(cart):\n    return Pricing().fee_for(cart.region)\n"),
        ("app/orders.py", "def list_orders(user):\n    return []\n"),
        ("tests/test_checkout.py", "from app.checkout import post_checkout\n\ndef test_post():\n    post_checkout(None)\n"),
        ("node_modules/lib/index.js", "function vendored() {}\n"),
    ] {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    }
    std::fs::write(dir.join(".gitignore"), "node_modules/\n").unwrap();
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(&dir).args(["-c", "user.email=t@example.test", "-c", "user.name=t"]).args(args).output();
    if git(&["init", "-q"]).is_ok_and(|o| o.status.success()) {
        git(&["add", "."]).unwrap();
        git(&["commit", "-qm", "one"]).unwrap();
        std::fs::write(dir.join("app/pricing.py"), std::fs::read_to_string(dir.join("app/pricing.py")).unwrap() + "\n# two\n").unwrap();
        git(&["commit", "-qam", "two"]).unwrap();
    } else {
        std::fs::create_dir_all(dir.join(".git")).unwrap(); // no git: still a checkout by its folder
    }
    dir
}

fn has_git() -> bool {
    Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn exception(project: &str, file: &Path, other: &str, ago_h: i64) -> String {
    let ts = (Utc::now() - chrono::Duration::hours(ago_h)).to_rfc3339();
    json!({
        "kind": "core.exception", "project": project, "ts": ts, "meta": {"level": "error"},
        "payload": {"class": "KeyError", "message": "'EU-SE'", "frames": [
            {"file": "/srv/app/node_modules/lib/index.js", "line": 1, "vendor": true},
            {"file": file.to_string_lossy(), "line": 5, "fn": "Pricing.fee_for"},
            {"file": other, "line": 4, "fn": "post_checkout"}
        ]},
        "origin": {"lang": "python", "file": file.to_string_lossy(), "line": 5}
    })
    .to_string()
}

#[tokio::test]
async fn ranks_the_failing_file_first_with_reasons() {
    let name = "shopfrag";
    let dir = repo(name);
    let (hub, _w) = Hub::start(Arc::new(SqliteStore::open_in_memory().unwrap()), HubConfig::default());
    // the same failure, from a container path for the second frame
    for h in [1, 5, 30] {
        put(&hub, exception(name, &dir.join("app/pricing.py"), "/srv/app/app/checkout.py", h)).await;
    }
    put(&hub, json!({"kind": "sql.query", "project": name, "payload": {"sql": "select 1", "duration_ms": 900}, "origin": {"file": dir.join("app/orders.py").to_string_lossy()}}).to_string()).await;

    let r = report(&hub, &Request { project: name.into(), ..Request::default() }).await.unwrap();
    assert_eq!(r.root.as_deref(), Some(dir.to_string_lossy().as_ref()), "found from the events");
    assert!(!r.pending);
    assert_eq!(r.files, 4, "node_modules is not indexed");
    let top = &r.spots[0];
    assert_eq!(top.path, "app/pricing.py");
    assert_eq!((top.failures, top.broke_here), (3, 3));
    assert!(top.reasons[0].starts_with("3 failures, last 1 h ago: KeyError: 'EU-SE'"), "{:?}", top.reasons);
    assert!(top.reasons.iter().any(|x| x == "no test mentions it"), "{:?}", top.reasons);
    assert_eq!(top.functions[0].name, "fee_for");
    assert_eq!(top.functions[0].failures, 3);
    assert_eq!(top.functions[0].line, Some(4));
    if has_git() {
        assert!(top.reasons.iter().any(|x| x.starts_with("changed in 2 commits")), "{:?}", top.reasons);
    }
    let checkout = r.spots.iter().find(|s| s.path == "app/checkout.py").unwrap();
    assert_eq!((checkout.failures, checkout.broke_here), (3, 0), "on the stack, from a container path");
    assert_eq!(checkout.tested, Some(true));
    let orders = r.spots.iter().find(|s| s.path == "app/orders.py").unwrap();
    assert_eq!(orders.slow_queries, 1);
    assert!(r.spots.iter().all(|s| !s.path.starts_with("tests/")), "tests are not ranked");
    assert!(r.headline.starts_with("app/pricing.py failed 3× in 30 days, last 1 h ago"), "{}", r.headline);

    let text = text::compact(&r);
    assert!(text.lines().count() < 12, "{text}");
    assert!(text.contains("1. app/pricing.py "), "{text}");

    let one = report(&hub, &Request { project: name.into(), path: Some("app/pricing.py".into()), ..Request::default() }).await.unwrap();
    assert_eq!(one.spots.len(), 1);
    let d = text::render(&one, Some("app/pricing.py"));
    assert!(d.contains("fee_for:4 failed 3×, no test"), "{d}");
    assert!(d.contains("discount:7 no test"), "{d}");
    assert!(d.contains("Failing events, newest first: "), "{d}");

    let m = map::code_map(&hub, &Request { project: name.into(), ..Request::default() }).await.unwrap();
    let paths: Vec<&str> = m.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["app/checkout.py", "app/orders.py", "app/pricing.py", "tests/test_checkout.py"], "every file, tests marked");
    let pricing = m.files.iter().find(|f| f.path == "app/pricing.py").unwrap();
    assert_eq!(pricing.level, Some(map::Level::High));
    let checkout = m.files.iter().find(|f| f.path == "app/checkout.py").unwrap();
    assert_eq!(checkout.level, Some(map::Level::Medium), "on a failing stack");
    let orders = m.files.iter().find(|f| f.path == "app/orders.py").unwrap();
    assert_eq!(orders.level, Some(map::Level::Medium), "slow queries");
    assert!(pricing.spot.as_ref().is_some_and(|s| s.failures == 3));
    assert!(m.files[3].test && m.files[3].spot.is_none());
    let t = map::render(&m, None);
    assert!(t.contains("app/ (3 files)\n"), "{t}");
    assert!(t.contains("  HIGH pricing.py "), "{t}");
    assert!(t.contains("1 other folders (1 files) have nothing fragile."), "{t}");
    let sub = map::code_map(&hub, &Request { project: name.into(), path: Some("tests".into()), ..Request::default() }).await.unwrap();
    assert_eq!(sub.files.len(), 1);
    assert!(map::render(&sub, Some("tests")).contains("  test_checkout.py (test)"));

    assert_eq!(resolve_file(name, "app/pricing.py"), Some(dir.join("app/pricing.py")));
    assert_eq!(resolve_file(name, "../etc/passwd"), None);
    assert_eq!(resolve_file("other", "app/pricing.py"), None);
}

#[tokio::test]
async fn a_root_from_another_project_is_refused_and_no_checkout_still_ranks() {
    let (hub, _w) = Hub::start(Arc::new(SqliteStore::open_in_memory().unwrap()), HubConfig::default());
    let other = repo("someoneelse");
    put(&hub, exception("ghost", Path::new("/nowhere/app/pricing.py"), "/nowhere/app/checkout.py", 2)).await;
    let r = report(&hub, &Request { project: "ghost".into(), root: Some(other.to_string_lossy().into()), ..Request::default() }).await.unwrap();
    assert_eq!(r.root, None, "a folder of another project is not read");
    assert_eq!(r.spots[0].path, "/nowhere/app/pricing.py");
    assert!(!r.spots[0].indexed);
    assert!(r.headline.contains("failed once"), "{}", r.headline);
    assert!(report(&hub, &Request { project: "*".into(), ..Request::default() }).await.is_err());
}

#[tokio::test]
async fn cached_only_never_waits_for_the_index() {
    let name = "shopcached";
    let dir = repo(name);
    let (hub, _w) = Hub::start(Arc::new(SqliteStore::open_in_memory().unwrap()), HubConfig::default());
    put(&hub, exception(name, &dir.join("app/pricing.py"), "/srv/app/app/checkout.py", 1)).await;
    let r = report(&hub, &Request { project: name.into(), cached: true, ..Request::default() }).await.unwrap();
    assert!(r.pending, "first call starts a build");
    assert_eq!(r.spots[0].path, "app/pricing.py", "runtime only meanwhile, named as the index would");
    assert!(r.spots[0].broke_here > 0);
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let r = report(&hub, &Request { project: name.into(), cached: true, ..Request::default() }).await.unwrap();
        if !r.pending {
            assert_eq!(r.spots[0].path, "app/pricing.py");
            return;
        }
    }
    panic!("the background build never finished");
}

/// Copies the polyglot fixture (tests/fixtures/polyglot) to a fresh folder that is a checkout.
fn polyglot(name: &str) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/polyglot");
    let dst = std::env::temp_dir().join(format!("glint-polyglot-{}-{name}", std::process::id())).join("polyglot");
    let _ = std::fs::remove_dir_all(&dst);
    fn copy(a: &Path, b: &Path) {
        std::fs::create_dir_all(b).unwrap();
        for e in std::fs::read_dir(a).unwrap().flatten() {
            let t = b.join(e.file_name());
            if e.file_type().unwrap().is_dir() { copy(&e.path(), &t) } else { std::fs::copy(e.path(), t).unwrap(); }
        }
    }
    copy(&src, &dst);
    std::fs::create_dir_all(dst.join(".git")).unwrap(); // a checkout by its folder; no git history needed
    dst
}

fn call_edges(ix: &Index) -> Vec<(String, String, bool)> {
    ix.graph
        .calls
        .iter()
        .map(|c| {
            let from = c.from.map_or(format!("{}:<top>", ix.records[c.from_file as usize].path), |f| format!("{}:{}", ix.records[f.file as usize].path, ix.records[f.file as usize].defs[f.def as usize].name));
            let to = format!("{}:{}", ix.records[c.to.file as usize].path, ix.records[c.to.file as usize].defs[c.to.def as usize].name);
            (from, to, c.ambiguous)
        })
        .collect()
}

fn import_edges(ix: &Index) -> Vec<(String, String)> {
    ix.graph.imports.iter().map(|(a, b)| (ix.records[*a as usize].path.clone(), ix.records[*b as usize].path.clone())).collect()
}

#[test]
fn the_polyglot_fixture_has_definitions_calls_and_imports_in_every_language() {
    let root = polyglot("graph");
    let ix = Index::build(&root, "polyglot".into());
    let extra = crate::parse::supported(crate::parse::Grammar::Kotlin);
    assert!(ix.records.iter().all(|r| r.grammar.is_some() || (!extra && r.path.ends_with(".kt"))), "every fixture file parsed with tree-sitter");
    let calls = call_edges(&ix);
    let imports = import_edges(&ix);
    for (from, to) in [
        ("app/checkout.py:post_checkout", "app/pricing.py:Pricing"),
        ("app/checkout.py:post_checkout", "app/pricing.py:fee_for"),
        ("app/pricing.py:fee_for", "app/tax.py:rate"),
        ("tests/test_checkout.py:test_post_checkout", "app/checkout.py:post_checkout"),
        ("web/cart.ts:renderCart", "web/total.ts:total"),
        ("src/lib.rs:run", "src/hub.rs:start"),
        ("src/hub.rs:start", "src/hub.rs:listen"),
        ("cmd/shop/main.go:main", "tax/rate.go:Rate"),
        ("scripts/build.sh:build", "scripts/lib.sh:compile_all"),
        ("scripts/build.sh:<top>", "scripts/build.sh:build"),
        ("jvm/shop/Cart.kt:total", "jvm/shop/Rates.java:rate"),
        ("php/Http/OrderController.php:store", "php/Models/Order.php:create"),
    ] {
        if !extra && from.contains(".kt") {
            continue;
        }
        assert!(calls.iter().any(|c| c.0 == from && c.1 == to && !c.2), "missing call {from} → {to} in {calls:#?}");
    }
    for (from, to) in [
        ("app/checkout.py", "app/pricing.py"),
        ("app/pricing.py", "app/tax.py"),
        ("tests/test_checkout.py", "app/checkout.py"),
        ("web/cart.ts", "web/total.ts"),
        ("src/lib.rs", "src/hub.rs"),
        ("cmd/shop/main.go", "tax/rate.go"),
        ("scripts/build.sh", "scripts/lib.sh"),
        ("jvm/shop/Cart.kt", "jvm/shop/Rates.java"),
        ("php/Http/OrderController.php", "php/Models/Order.php"),
    ] {
        if !extra && from.contains(".kt") {
            continue;
        }
        assert!(imports.iter().any(|i| i.0 == from && i.1 == to), "missing import {from} → {to} in {imports:#?}");
    }
    // fan-in and tests come from the graph now
    let at = |p: &str| &ix.files[ix.position(p).unwrap()];
    assert_eq!(at("app/pricing.py").fan_in, 1);
    assert_eq!(at("app/tax.py").fan_in, 1);
    assert_eq!(at("app/checkout.py").tested, Some(true), "a test calls it");
    assert_eq!(at("app/pricing.py").tested, Some(false));
    assert_eq!(at("src/hub.rs").tested, Some(false));
}

#[tokio::test]
async fn an_edited_file_is_parsed_again_alone_and_the_index_survives_a_restart() {
    let root = polyglot("incremental");
    let cache = root.parent().unwrap().join("cache");
    set_cache_dir(Some(cache.clone()));
    let ix = refresh_now(root.clone(), "polyglot".into()).await.unwrap();
    assert_eq!(ix.parsed, ix.records.len(), "first build parses everything");
    assert!(std::fs::read_dir(&cache).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("polyglot-")), "saved to disk");

    // nothing changed: nothing parsed
    let again = refresh_now(root.clone(), "polyglot".into()).await.unwrap();
    assert_eq!(again.parsed, 0);

    // renderCart stops calling total and calls a new helper; mtime must move
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(root.join("web/cart.ts"), "import { total } from './total';\nexport function renderCart(items: number[]): string {\n  return fmt(items);\n}\nfunction fmt(x: number[]): string { return String(x); }\n").unwrap();
    let after = refresh_now(root.clone(), "polyglot".into()).await.unwrap();
    assert_eq!(after.parsed, 1, "only the edited file");
    let calls = call_edges(&after);
    assert!(!calls.iter().any(|c| c.0 == "web/cart.ts:renderCart" && c.1 == "web/total.ts:total"));
    assert!(calls.iter().any(|c| c.0 == "web/cart.ts:renderCart" && c.1 == "web/cart.ts:fmt"));
    assert!(import_edges(&after).iter().any(|i| i.0 == "web/cart.ts" && i.1 == "web/total.ts"), "the import is still there");

    // a restarted glintd: nothing in memory, the saved index answers at once, marked stale
    index::forget(&root);
    match index_for(root.clone(), "polyglot".into(), false).await {
        Cached::Ready { index, stale } => {
            assert!(stale, "loaded from disk; a refresh runs");
            assert!(call_edges(&index).iter().any(|c| c.1 == "web/cart.ts:fmt"), "the saved index is the latest");
        }
        Cached::Building => panic!("the saved index was not loaded"),
    }
    set_cache_dir(None);
}

#[tokio::test]
async fn the_graph_answers_for_a_file_and_a_symbol_with_failures_on_the_path() {
    let root = polyglot("nav");
    let (hub, _w) = Hub::start(Arc::new(SqliteStore::open_in_memory().unwrap()), HubConfig::default());
    put(&hub, json!({"kind": "core.exception", "project": "polyglot", "meta": {"level": "error"},
        "payload": {"class": "KeyError", "message": "'XX'", "frames": [
            {"file": root.join("app/pricing.py").to_string_lossy(), "line": 6, "fn": "Pricing.fee_for"},
            {"file": root.join("app/checkout.py").to_string_lossy(), "line": 5, "fn": "post_checkout"}]},
        "origin": {"file": root.join("app/pricing.py").to_string_lossy(), "line": 6}}).to_string()).await;
    let req = |file: Option<&str>, symbol: Option<&str>, depth| nav::GraphRequest { project: "polyglot".into(), root: None, file: file.map(Into::into), symbol: symbol.map(Into::into), depth };

    let a = nav::graph(&hub, &req(Some("app/pricing.py"), None, None)).await.unwrap();
    let f = a.file.as_ref().unwrap();
    assert_eq!(f.parser, "tree-sitter");
    assert_eq!(f.imports, ["app/tax.py"]);
    assert_eq!(f.imported_by, ["app/checkout.py"]);
    let fee = f.functions.iter().find(|x| x.name == "fee_for").unwrap();
    assert_eq!(fee.failures, 1);
    assert_eq!(fee.callers.len(), 1);
    assert_eq!(fee.callers[0].name.as_deref(), Some("post_checkout"));
    assert_eq!(fee.failing_callers, 1, "post_checkout failed too (on the stack)");
    assert_eq!(fee.callees[0].name.as_deref(), Some("rate"));
    let t = nav::render(&a);
    assert!(t.contains("fee_for:5 failed 1× ← 1 (post_checkout) · → 1 (rate) · called by 1 function that failed"), "{t}");

    let a = nav::graph(&hub, &req(None, Some("Pricing.fee_for"), Some(2))).await.unwrap();
    let m = &a.symbol.as_ref().unwrap()[0];
    assert_eq!(m.file, "app/pricing.py");
    let callers: Vec<(&str, usize)> = m.callers.iter().map(|l| (l.name.as_deref().unwrap_or("?"), l.depth)).collect();
    assert_eq!(callers, [("post_checkout", 1), ("test_post_checkout", 2)]);
    let t = nav::render(&a);
    assert!(t.contains("  Callers (2):\n    post_checkout app/checkout.py:4 [failed 1×]\n      test_post_checkout tests/test_checkout.py:4\n"), "{t}");
    assert!(t.len() < 600, "compact: {} bytes", t.len());

    let a = nav::graph(&hub, &req(Some("nope.py"), None, None)).await.unwrap();
    assert!(a.note.as_deref().unwrap().contains("not a source file"));
}

#[test]
fn a_common_name_answers_compactly() {
    let link = |name: &str, file: &str, ambiguous| nav::Link { name: Some(name.into()), file: file.into(), line: 3, at: 9, ambiguous, failures: 0, depth: 1 };
    let callees = vec![link("exit", "a.rs", true), link("exit", "b.rs", true), link("exit", "c.rs", true), link("exit", "d.rs", true), link("load", "e.rs", false)];
    let m = |file: &str| nav::SymbolMatch { name: "main".into(), file: file.into(), line: 1, failures: 0, callers: vec![], callees: callees.clone() };
    let a = nav::GraphAnswer {
        project: "p".into(), root: None, root_from: String::new(), pending: false, stale: false, file: None,
        symbol: Some((1..=5).map(|i| m(&format!("bin/{i}.rs"))).collect()), note: None,
    };
    let t = nav::render(&a);
    assert!(t.contains("    exit ×4 (ambiguous): a.rs:3, b.rs:3, c.rs:3, +1 more\n    load e.rs:3\n"), "{t}");
    assert_eq!(t.matches("Callees (5)").count(), 3, "three definitions in full: {t}");
    assert!(t.contains("2 more definitions with this name (pass file=<path> for one of them):\n  main bin/4.rs:1 ← 0 · → 5\n"), "{t}");
}

#[tokio::test]
async fn a_failure_names_its_callers_and_what_they_pass() {
    let name = "shopat";
    let dir = repo(name);
    let (hub, _w) = Hub::start(Arc::new(SqliteStore::open_in_memory().unwrap()), HubConfig::default());
    put(&hub, exception(name, &dir.join("app/pricing.py"), &dir.join("app/checkout.py").to_string_lossy(), 0)).await;
    let e = hub.query(glint_core::Query { project: Some(name.into()), ..Default::default() }).await.unwrap().pop().unwrap();
    // A build that cannot finish in no time says it is pending; then the lines come.
    let mut got = at::at_failure(&e, None, std::time::Duration::ZERO).await;
    if got.pending {
        got = at::at_failure(&e, None, std::time::Duration::from_secs(5)).await;
    }
    assert!(!got.pending);
    assert_eq!(got.lines.len(), 2, "{:?}", got.lines);
    assert_eq!(got.lines[0], "Code: fee_for (app/pricing.py:4) is called from app/checkout.py:4 post_checkout (on the stack)");
    assert_eq!(got.lines[1], "`region` on the failing line is a parameter: app/checkout.py:4 passes `cart.region`");
    // short: two lines an agent reads at a glance
    assert!(got.lines.iter().map(String::len).sum::<usize>() < 300);
    // a line outside any function, or a file the index does not know: nothing
    let ix = Index::build(&dir, name.into());
    assert!(at::describe(&ix, &dir.join("app/pricing.py").to_string_lossy(), 1, &[], "").is_empty());
    assert!(at::describe(&ix, "/elsewhere/x.py", 3, &[], "").is_empty());
}
