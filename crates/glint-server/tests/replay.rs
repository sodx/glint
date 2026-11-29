//! Replay and generated tests end to end: a recorded request run, a tiny app on loopback, the
//! redaction rules, the loopback-only rule and the confirmation for methods that change data.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use glint_core::{Hub, HubConfig};
use glint_store_sqlite::SqliteStore;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn start() -> SocketAddr {
    let store = SqliteStore::open_in_memory().unwrap();
    let (hub, _writer) = Hub::start(Arc::new(store), HubConfig::default());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(glint_server::serve(listener, hub, glint_server::Options::default(), std::future::pending()));
    addr
}

fn client() -> reqwest::Client {
    let mut h = reqwest::header::HeaderMap::new();
    h.insert("x-glint", "1".parse().unwrap());
    reqwest::Client::builder().default_headers(h).build().unwrap()
}

/// An app that answers 500 and keeps every raw request it got.
async fn app() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let keep = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let keep = keep.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 65536];
                let mut got = Vec::new();
                loop {
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let len = text[..end].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                        if got.len() >= end + 4 + len {
                            break;
                        }
                    }
                }
                keep.lock().unwrap().push(String::from_utf8_lossy(&got).to_string());
                let _ = s.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Type: text/plain\r\nContent-Length: 4\r\n\r\nboom").await;
            });
        }
    });
    (addr, seen)
}

async fn record(glint: SocketAddr, url: &str, method: &str) -> String {
    let res = client()
        .post(format!("http://{glint}/v1/events"))
        .json(&json!([{
            "run": "python-01REC", "project": "shop", "kind": "core.measure", "origin": {"lang": "python"},
            "meta": {"label": "Flask", "level": "error"},
            "payload": {"name": format!("{method} /login → 500"), "method": method, "url": url, "route": "/login", "status": 500,
                "request": {
                    "headers": {"Authorization": "Bearer sk-live-abcdefabcdef", "Content-Type": "application/json", "Cookie": "session=abc123", "X-Trace": "t1"},
                    "body": "{\"user\": \"ann\", \"password\": \"hunter2\"}"
                }}
        }]))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 202);
    "python-01REC".into()
}

#[tokio::test]
async fn secrets_are_redacted_and_must_be_filled_in() {
    let glint = start().await;
    let (app, seen) = app().await;
    let run = record(glint, &format!("http://localhost:{}/login?x=1", app.port()), "POST").await;
    let http = client();

    // Stored redacted: the secrets are not in the event, nor in the curl.
    let got: Value = http.get(format!("http://{glint}/v1/replay?run={run}")).send().await.unwrap().json().await.unwrap();
    let curl = got["curl"].as_str().unwrap();
    for secret in ["sk-live-abcdefabcdef", "hunter2", "abc123", "[redacted]"] {
        assert!(!curl.contains(secret), "{secret} in {curl}");
    }
    let names: Vec<&str> = got["fill"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["AUTHORIZATION", "COOKIE", "PASSWORD"], "{got}");
    assert_eq!(got["safe"], false);

    // A POST needs a confirmation, and the redacted values.
    let r = http.post(format!("http://{glint}/v1/replay")).json(&json!({"run": run})).send().await.unwrap();
    assert_eq!(r.status(), 409);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["error"], "needs_values");
    let fill = json!({"AUTHORIZATION": "Bearer real-token", "COOKIE": "session=real", "PASSWORD": "pw"});
    let r = http.post(format!("http://{glint}/v1/replay")).json(&json!({"run": run, "fill": fill})).send().await.unwrap();
    assert_eq!(r.status(), 409);
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "needs_confirm");
    assert!(seen.lock().unwrap().is_empty(), "nothing is sent before both");

    let r = http.post(format!("http://{glint}/v1/replay")).json(&json!({"run": run, "fill": fill, "confirm": true})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let done: Value = r.json().await.unwrap();
    assert_eq!(done["status"], 500);
    assert_eq!(done["body"], "boom");
    let new_run = done["run"].as_str().unwrap().to_owned();
    assert!(new_run.starts_with("replay-"));

    let sent = seen.lock().unwrap()[0].clone();
    assert!(sent.starts_with("POST /login?x=1 HTTP/1.1\r\n"), "{sent}");
    assert!(sent.contains("Authorization: Bearer real-token\r\n") && sent.contains("Cookie: session=real\r\n"), "{sent}");
    assert!(sent.contains(&format!("X-Glint-Run: {new_run}\r\n")) && sent.contains("X-Glint-Replay-Of: python-01REC\r\n"), "{sent}");
    assert!(sent.ends_with("{\"user\": \"ann\", \"password\": \"pw\"}"), "{sent}");
    assert!(!sent.contains("[redacted]"));

    // The answer is a new run linked to the original, and the original lists it; the filled-in
    // values are not stored.
    let events: Value = http.get(format!("http://{glint}/v1/events?run={new_run}")).send().await.unwrap().json().await.unwrap();
    let e = &events["events"][0];
    assert_eq!(e["payload"]["replay_of"], "python-01REC");
    assert_eq!(e["payload"]["status"], 500);
    assert!(!events.to_string().contains("real-token"));
    let again: Value = http.get(format!("http://{glint}/v1/replay?run={run}")).send().await.unwrap().json().await.unwrap();
    assert_eq!(again["replays"][0]["run"], new_run.as_str(), "{again}");

    // The generated tests carry placeholders, never the redacted marker.
    for runner in ["pytest", "jest", "vitest", "laravel", "phpunit"] {
        let g: Value = http.get(format!("http://{glint}/v1/testgen?run={run}&runner={runner}")).send().await.unwrap().json().await.unwrap();
        let code = g["code"].as_str().unwrap();
        assert!(code.contains("python-01REC") && code.contains("PASSWORD") && !code.contains("[redacted]") && !code.contains("hunter2"), "{runner}: {code}");
    }
}

#[tokio::test]
async fn only_this_machine_is_replayed_to() {
    let glint = start().await;
    let http = client();
    for url in ["http://example.com/login", "http://192.168.1.20:8000/login", "http://localhost.evil.test/login", "https://localhost/login"] {
        let _ = record(glint, url, "GET").await;
        let r = http
            .post(format!("http://{glint}/v1/replay"))
            .json(&json!({"run": "python-01REC", "fill": {"AUTHORIZATION": "a", "COOKIE": "c", "PASSWORD": "p"}, "confirm": true}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400, "{url}");
        let body: Value = r.json().await.unwrap();
        assert_eq!(body["error"], "refused", "{url}: {body}");
    }
}

#[tokio::test]
async fn replay_needs_the_glint_header() {
    let glint = start().await;
    let r = reqwest::Client::new().post(format!("http://{glint}/v1/replay")).json(&json!({"run": "x"})).send().await.unwrap();
    assert_eq!(r.status(), 403);
    let r = reqwest::Client::new()
        .post(format!("http://{glint}/v1/replay"))
        .header("origin", "http://localhost:3000")
        .json(&json!({"run": "x"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "a dev page may not make glintd replay requests");
}

/// A request recorded by a container or a phone named its own loopback, not this machine's, so
/// glintd never sends it from here; Copy as curl still works.
#[tokio::test]
async fn requests_recorded_on_another_machine_are_never_resent() {
    let store = glint_store_sqlite::SqliteStore::open_in_memory().unwrap();
    let (hub, _writer) = glint_core::Hub::start(Arc::new(store), glint_core::HubConfig::default());
    let main = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let glint = main.local_addr().unwrap();
    tokio::spawn(glint_server::serve(main, hub.clone(), glint_server::Options::default(), std::future::pending()));
    let remote = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let raddr = remote.local_addr().unwrap();
    tokio::spawn(glint_server::serve_remote(remote, hub, std::future::pending()));
    let (app, seen) = app().await;

    let sent = reqwest::Client::new()
        .post(format!("http://{raddr}/v1/events"))
        .json(&json!([{"run": "python-01FAR", "project": "shop", "kind": "core.measure", "meta": {"level": "error"},
            "payload": {"name": "GET /x → 500", "method": "GET", "url": format!("http://{app}/x"), "status": 500, "request": {"headers": {}}}}]))
        .send()
        .await
        .unwrap();
    assert_eq!(sent.status(), 202);
    let r = client().post(format!("http://{glint}/v1/replay")).json(&json!({"run": "python-01FAR"})).send().await.unwrap();
    assert_eq!(r.status(), 400);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["error"], "refused", "{body}");
    assert!(body["message"].as_str().unwrap().contains("another machine"), "{body}");
    assert!(seen.lock().unwrap().is_empty(), "nothing reached the app");
    let curl = client().get(format!("http://{glint}/v1/replay?run=python-01FAR")).send().await.unwrap();
    assert_eq!(curl.status(), 200);
}
