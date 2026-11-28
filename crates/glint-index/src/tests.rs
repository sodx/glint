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
    assert_eq!(r.spots[0].path, dir.join("app/pricing.py").to_string_lossy(), "runtime only meanwhile");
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
