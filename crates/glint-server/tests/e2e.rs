//! End to end: a real listener, a real SQLite store, HTTP and WebSocket clients.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use glint_core::{Hub, HubConfig};
use glint_store_sqlite::SqliteStore;
use serde_json::{Value, json};
use tokio::net::TcpListener;

async fn start() -> SocketAddr {
    let store = SqliteStore::open_in_memory().unwrap();
    let (hub, _writer) = Hub::start(Arc::new(store), HubConfig::default());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(glint_server::serve(listener, hub, glint_server::Options::default(), std::future::pending()));
    addr
}

/// Glint's own clients (the window, the CLI) send `X-Glint: 1`.
fn client() -> reqwest::Client {
    let mut h = reqwest::header::HeaderMap::new();
    h.insert("x-glint", "1".parse().unwrap());
    reqwest::Client::builder().default_headers(h).build().unwrap()
}

#[tokio::test]
async fn posted_events_stream_live_and_are_queryable() {
    let addr = start().await;
    let mut ws_req = tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(format!("ws://{addr}/v1/stream?kind=core.*")).unwrap();
    ws_req.headers_mut().insert("x-glint", "1".parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(ws_req)
        .await
        .unwrap();
    let http = client();

    let res = http
        .post(format!("http://{addr}/v1/events"))
        .json(&json!([
            {"kind": "core.value", "payload": {"value": 42}, "origin": {"file": "/app/x.php", "line": 12}},
            {"kind": "sql.query", "payload": {"sql": "select 1"}},
            {"kind": "not-a-kind", "payload": 1}
        ]))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 202);
    let ack: Value = res.json().await.unwrap();
    assert_eq!(ack["accepted"], 2);
    assert_eq!(ack["rejected"][0]["index"], 2);
    let id = ack["ids"][0].as_str().unwrap().to_owned();

    // The stream filter is core.*, so only the value arrives.
    let msg = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.unwrap().unwrap().unwrap();
    let live: Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
    assert_eq!(live["id"], id.as_str());
    assert_eq!(live["payload"]["value"], 42);
    assert_eq!(live["origin"]["line"], 12);

    let list: Value = http
        .get(format!("http://{addr}/v1/events?kind=sql.*"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["events"].as_array().unwrap().len(), 1);
    assert_eq!(list["events"][0]["payload"]["sql"], "select 1");

    let one = http.get(format!("http://{addr}/v1/events/{id}")).send().await.unwrap();
    assert_eq!(one.status(), 200);
    let missing = http.get(format!("http://{addr}/v1/events/nope")).send().await.unwrap();
    assert_eq!(missing.status(), 404);
}

#[tokio::test]
async fn ndjson_is_accepted() {
    let addr = start().await;
    let res = client()
        .post(format!("http://{addr}/v1/events"))
        .header("content-type", "application/x-ndjson")
        .body("{\"kind\":\"core.log\",\"payload\":{\"message\":\"a\"}}\n{\"kind\":\"core.log\",\"payload\":{\"message\":\"b\"}}\n")
        .send()
        .await
        .unwrap();
    let ack: Value = res.json().await.unwrap();
    assert_eq!(ack["accepted"], 2);
    // Read-your-writes: a GET right after the POST sees the events.
    let list: Value = client().get(format!("http://{addr}/v1/events?kind=core.log")).send().await.unwrap().json().await.unwrap();
    assert_eq!(list["events"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn bad_bodies_hosts_and_origins_are_refused() {
    let addr = start().await;
    let http = client();
    let url = format!("http://{addr}/v1/events");

    let bad = http.post(&url).body("not json").send().await.unwrap();
    assert_eq!(bad.status(), 400);

    let foreign = http
        .post(&url)
        .header("origin", "https://evil.example")
        .body(r#"{"kind":"core.value","payload":1}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), 403);

    let same = http
        .post(&url)
        .header("origin", format!("http://{addr}"))
        .body(r#"{"kind":"core.value","payload":1}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(same.status(), 202);

    let rebound = http.get(&url).header("host", format!("evil.example:{}", addr.port())).send().await.unwrap();
    assert_eq!(rebound.status(), 403);
}

/// An extension named in `extension_origins` may send events for the pages it carries the browser
/// script to (ADR 0009), and do nothing else; other extensions may not.
#[tokio::test]
async fn listed_extensions_send_events_only() {
    let addr = start().await;
    let ours = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
    glint_server::set_extension_origins(vec![ours.to_owned()]);
    let plain = reqwest::Client::new();
    let events = format!("http://{addr}/v1/events");
    let body = r#"{"kind":"core.value","payload":1}"#;

    let sent = plain.post(&events).header("origin", ours).header("content-type", "application/json").body(body).send().await.unwrap();
    assert_eq!(sent.status(), 202);
    assert_eq!(sent.headers()["access-control-allow-origin"], ours);
    let preflight = plain.request(reqwest::Method::OPTIONS, &events).header("origin", ours).header("access-control-request-method", "POST").send().await.unwrap();
    assert_eq!(preflight.status(), 204);

    let other = plain.post(&events).header("origin", "chrome-extension://ponmlkjihgfedcbaponmlkjihgfedcba").body(body).send().await.unwrap();
    assert_eq!(other.status(), 403);
    assert!(other.text().await.unwrap().contains("extension_origins"));
    for (m, p) in [(reqwest::Method::GET, "/v1/events"), (reqwest::Method::GET, "/v1/settings"), (reqwest::Method::POST, "/v1/open"), (reqwest::Method::GET, "/v1/runs")] {
        let r = plain.request(m.clone(), format!("http://{addr}{p}")).header("origin", ours).header("x-glint", "1").send().await.unwrap();
        assert_eq!(r.status(), 403, "{m} {p}");
    }
}

/// Settings reads where the Chrome extension's copy is and which ID glintd allows; only the window
/// or a program with `X-Glint` may ask.
#[tokio::test]
async fn says_where_the_chrome_extension_is() {
    let addr = start().await;
    let v: Value = client().get(format!("http://{addr}/v1/extension")).send().await.unwrap().json().await.unwrap();
    assert!(v["path"].as_str().unwrap().ends_with(".glint/extension"), "{v}");
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["id"], "lnfjipcjcibfhooimndncmjjeebbdmfe");
    assert!(v["current"].is_boolean());
    let bare = reqwest::Client::new().get(format!("http://{addr}/v1/extension")).send().await.unwrap();
    assert_eq!(bare.status(), 403);
    let page = reqwest::Client::new().post(format!("http://{addr}/v1/extension/reveal")).header("origin", "http://localhost:5173").send().await.unwrap();
    assert_eq!(page.status(), 403);
}

#[tokio::test]
async fn serves_ui_and_info() {
    let addr = start().await;
    let http = client();
    let res = http.get(format!("http://{addr}/")).send().await.unwrap();
    let csp = res.headers()["content-security-policy"].to_str().unwrap().to_owned();
    let page = res.text().await.unwrap();
    assert!(page.contains("<title>Glint</title>"));
    // Only the page's own scripts run: each carries this response's nonce, and nothing else may.
    let nonce = csp.split("'nonce-").nth(1).and_then(|s| s.split('\'').next()).unwrap();
    assert_eq!(nonce.len(), 32);
    assert!(!page.contains("<script>"));
    assert_eq!(page.matches(&format!("<script nonce=\"{nonce}\">")).count(), 2);
    assert!(csp.contains(&format!("ws://{addr}")), "{csp}");
    assert!(!csp.contains("unsafe-inline';") || csp.contains("script-src 'nonce-"), "{csp}");
    let info: Value = http.get(format!("http://{addr}/v1/info")).send().await.unwrap().json().await.unwrap();
    assert_eq!(info["protocol"][0], 1);
}

#[tokio::test]
async fn native_pause_long_poll_and_resume() {
    let addr = start().await;
    let http = client();
    http.post(format!("http://{addr}/v1/events"))
        .json(&json!({"id": "pz", "kind": "ctl.pause", "payload": {"reason": "inspect"}}))
        .send()
        .await
        .unwrap();
    let still = http.get(format!("http://{addr}/v1/ctl/pz?timeout_s=1")).send().await.unwrap();
    assert_eq!(still.status(), 204);

    let waiter = {
        let http = http.clone();
        tokio::spawn(async move { http.get(format!("http://{addr}/v1/ctl/pz?timeout_s=10")).send().await.unwrap() })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    let res = http.post(format!("http://{addr}/v1/ctl/pz/resume")).json(&json!({"value": {"ok": true}, "by": "ui"})).send().await.unwrap();
    assert_eq!(res.status(), 200);
    let answer: Value = waiter.await.unwrap().json().await.unwrap();
    assert_eq!(answer, json!({"action": "continue", "value": {"ok": true}}));

    let again = http.post(format!("http://{addr}/v1/ctl/pz/resume")).send().await.unwrap();
    assert_eq!(again.status(), 409);
    let unknown = http.get(format!("http://{addr}/v1/ctl/nope?timeout_s=1")).send().await.unwrap();
    assert_eq!(unknown.status(), 404);
}

#[tokio::test]
async fn mcp_over_http() {
    let addr = start().await;
    let http = client();
    let url = format!("http://{addr}/mcp");
    let init = http
        .post(&url)
        .header("accept", "application/json, text/event-stream")
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "0"}}}))
        .send()
        .await
        .unwrap();
    assert_eq!(init.status(), 200);
    assert!(init.headers().contains_key("mcp-session-id"));
    let body: Value = init.json().await.unwrap();
    assert_eq!(body["result"]["serverInfo"]["name"], "glint");

    let note = http.post(&url).json(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).send().await.unwrap();
    assert_eq!(note.status(), 202);

    http.post(format!("http://{addr}/v1/events")).json(&json!({"kind": "core.log", "payload": {"message": "seen by agent"}})).send().await.unwrap();
    let res: Value = http
        .post(&url)
        .json(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "glint_events", "arguments": {}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(res["result"]["content"][0]["text"].as_str().unwrap().contains("seen by agent"));

    let bad = http.post(&url).body("{nope").send().await.unwrap();
    assert_eq!(bad.status(), 400);
    let foreign = http.post(&url).header("origin", "https://evil.example").json(&json!({"jsonrpc": "2.0", "id": 3, "method": "ping"})).send().await.unwrap();
    assert_eq!(foreign.status(), 403);
}

/// An HTTP client that names no project: the first tool call asks for its workspace roots over
/// SSE, and the answer scopes that call and later ones. `/mcp?project=` scopes without asking.
#[tokio::test]
async fn mcp_scopes_http_clients_by_workspace_root() {
    let addr = start().await;
    let http = reqwest::Client::new();
    let url = format!("http://{addr}/mcp");
    for (project, class) in [("alpha", "AlphaError"), ("beta", "BetaError")] {
        http.post(format!("http://{addr}/v1/events"))
            .json(&json!({"kind": "core.exception", "project": project, "payload": {"class": class, "message": "x"}}))
            .send()
            .await
            .unwrap();
    }
    let call = json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "glint_last_error", "arguments": {}}});
    let dir = std::env::temp_dir().join(format!("glint-e2e-roots-{}", std::process::id())).join("beta");
    std::fs::create_dir_all(&dir).unwrap();

    let sid = "glint-e2e-claude-code";
    let mut res = http
        .post(&url)
        .header("accept", "application/json, text/event-stream")
        .header("mcp-session-id", sid)
        .json(&call)
        .send()
        .await
        .unwrap();
    assert!(res.headers()["content-type"].to_str().unwrap().starts_with("text/event-stream"));
    let mut text = String::new();
    let mut answered = false;
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(5), res.chunk()).await.unwrap().unwrap() {
        text.push_str(&String::from_utf8_lossy(&chunk));
        if !answered && let Some(line) = text.lines().find(|l| l.starts_with("data:") && l.contains("roots/list")) {
            let ask: Value = serde_json::from_str(line.trim_start_matches("data:").trim()).unwrap();
            let answer = json!({"jsonrpc": "2.0", "id": ask["id"], "result": {"roots": [{"uri": format!("file://{}", dir.display())}]}});
            let r = http.post(&url).header("mcp-session-id", sid).json(&answer).send().await.unwrap();
            assert_eq!(r.status(), 202);
            answered = true;
        }
    }
    assert!(answered, "{text}");
    let reply = text.lines().rfind(|l| l.starts_with("data:")).unwrap();
    let reply: Value = serde_json::from_str(reply.trim_start_matches("data:").trim()).unwrap();
    let t = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert!(t.starts_with("Project: beta (the agent's workspace") && t.contains("BetaError") && !t.contains("AlphaError"), "{t}");

    // Later calls of that session are plain JSON, still scoped.
    let res: Value = http.post(&url).header("accept", "application/json, text/event-stream").header("mcp-session-id", sid).json(&call).send().await.unwrap().json().await.unwrap();
    assert!(res["result"]["content"][0]["text"].as_str().unwrap().contains("BetaError"));

    // A per-project URL needs no roots.
    let res: Value = http.post(format!("{url}?project=alpha")).header("mcp-session-id", "other").json(&call).send().await.unwrap().json().await.unwrap();
    let t = res["result"]["content"][0]["text"].as_str().unwrap();
    assert!(t.starts_with("Project: alpha (named by the connection)") && t.contains("AlphaError"), "{t}");
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[tokio::test]
async fn claude_code_hooks_become_agent_events() {
    let addr = start().await;
    let http = client();
    let url = format!("http://{addr}/v1/hooks/claude-code");
    let common = json!({"session_id": "S9", "transcript_path": "/t.jsonl", "cwd": "/Users/me/src/shop"});
    let with = |extra: Value| {
        let mut v = common.clone();
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    for body in [
        with(json!({"hook_event_name": "UserPromptSubmit", "prompt": "run the tests"})),
        with(json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "cargo test"}, "tool_use_id": "tu1"})),
        with(json!({"hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": "cargo test"}, "tool_use_id": "tu1", "tool_response": {"stdout": "ok", "stderr": "", "interrupted": false}})),
    ] {
        let res = http.post(&url).json(&body).send().await.unwrap();
        assert_eq!(res.status(), 200);
    }
    let got: Value = http.get(format!("http://{addr}/v1/events?run=claude-code:S9")).send().await.unwrap().json().await.unwrap();
    let kinds: Vec<_> = got["events"].as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap().to_owned()).collect();
    assert_eq!(kinds, ["agent.step", "agent.tool_call", "agent.tool_result", "core.update"]);
    assert_eq!(got["events"][2]["parent"], "cc-S9-tu1");
    assert_eq!(got["events"][0]["project"], "shop");

    assert_eq!(http.post(format!("http://{addr}/v1/hooks/aider")).json(&common).send().await.unwrap().status(), 404);
    // Other agents' hooks come in Claude Code's shape (glint hook --agent) under their own run.
    let codex = with(json!({"hook_event_name": "UserPromptSubmit", "session_id": "X1", "prompt": "fix it"}));
    assert_eq!(http.post(format!("http://{addr}/v1/hooks/codex")).json(&codex).send().await.unwrap().status(), 200);
    let got: Value = http.get(format!("http://{addr}/v1/events?run=codex:X1")).send().await.unwrap().json().await.unwrap();
    assert_eq!(got["events"][0]["origin"]["framework"], "codex");
    assert_eq!(http.post(&url).body("nope").send().await.unwrap().status(), 400);
}

#[tokio::test]
async fn runs_are_listed_newest_first() {
    let addr = start().await;
    let http = client();
    http.post(format!("http://{addr}/v1/events"))
        .json(&json!([
            {"kind": "core.log", "payload": {"message": "a"}, "run": "r1", "project": "shop"},
            {"kind": "core.exception", "payload": {"class": "E", "message": "boom"}, "run": "r2", "project": "shop"},
            {"kind": "core.log", "payload": {"message": "b"}, "run": "r3", "project": "blog"}
        ]))
        .send()
        .await
        .unwrap();
    let all: Value = http.get(format!("http://{addr}/v1/runs")).send().await.unwrap().json().await.unwrap();
    let ids: Vec<_> = all["runs"].as_array().unwrap().iter().map(|r| r["run"].as_str().unwrap().to_owned()).collect();
    assert_eq!(ids, ["r3", "r2", "r1"]);
    let shop: Value = http.get(format!("http://{addr}/v1/runs?project=shop")).send().await.unwrap().json().await.unwrap();
    assert_eq!(shop["runs"][0]["errors"], 1);
    assert_eq!(shop["runs"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn only_glints_own_clients_read_or_change_anything() {
    let addr = start().await;
    let bare = reqwest::Client::new();
    // Programs send events and wait for their pause with no header.
    let sent = bare.post(format!("http://{addr}/v1/events")).json(&json!({"kind": "core.value", "payload": 1})).send().await.unwrap();
    assert_eq!(sent.status(), 202);
    assert_eq!(bare.get(format!("http://{addr}/")).send().await.unwrap().status(), 200);
    // Reading and changing need the header.
    for (method, path) in [("GET", "/v1/events"), ("GET", "/v1/info"), ("GET", "/v1/setup"), ("POST", "/v1/data/clear"), ("GET", "/v1/ctl")] {
        let req = bare.request(method.parse().unwrap(), format!("http://{addr}{path}"));
        let res = req.send().await.unwrap();
        assert_eq!(res.status(), 403, "{method} {path}");
        assert!(res.text().await.unwrap().contains("X-Glint"), "{method} {path}");
    }
    assert_eq!(client().get(format!("http://{addr}/v1/events")).send().await.unwrap().status(), 200);
    // A page's `<img src=".../v1/setup">` (no Origin, Sec-Fetch-Site: cross-site) is refused,
    // also when it is sent to a route that would otherwise take the header.
    for site in ["cross-site", "same-site"] {
        let img = bare.get(format!("http://{addr}/v1/setup")).header("sec-fetch-site", site).header("sec-fetch-mode", "no-cors").send().await.unwrap();
        assert_eq!(img.status(), 403, "{site}");
        assert!(img.text().await.unwrap().contains("another site"));
    }
    // A no-cors POST from another origin carries that Origin and is refused.
    let form = bare.post(format!("http://{addr}/v1/setup")).header("origin", "https://evil.example").header("sec-fetch-site", "cross-site").send().await.unwrap();
    assert_eq!(form.status(), 403);
    let mcp = bare.post(format!("http://{addr}/mcp")).header("origin", "http://localhost:5173").json(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})).send().await.unwrap();
    assert_eq!(mcp.status(), 403);
    // Coding agents reach /mcp without the header.
    let ping = bare.post(format!("http://{addr}/mcp")).json(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})).send().await.unwrap();
    assert_eq!(ping.status(), 200);
}

#[tokio::test]
async fn llm_calls_become_eval_cases_over_http() {
    let addr = start().await;
    let http = client();
    let ack: Value = http
        .post(format!("http://{addr}/v1/events"))
        .json(&json!([
            {"kind": "llm.call", "project": "shop", "payload": {"model": "m1", "messages": [{"role": "user", "content": "capital of France?"}],
              "output": [{"role": "assistant", "content": "Lyon"}], "stop_reason": ["end_turn"]}},
            {"kind": "core.value", "payload": {"value": 1}}
        ]))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let (call, value) = (ack["ids"][0].as_str().unwrap(), ack["ids"][1].as_str().unwrap());

    let add: Value = http
        .post(format!("http://{addr}/v1/evals/geo"))
        .json(&json!({"ids": [call, value], "label": "fail", "note": "must say Paris"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(add["added"], 1);
    assert!(add["skipped"][0].as_str().unwrap().contains("not an llm.call"), "{add}");

    let bad = http.post(format!("http://{addr}/v1/evals/a%20b")).json(&json!({"ids": [call]})).send().await.unwrap();
    assert_eq!(bad.status(), 400);

    let ds: Value = http.get(format!("http://{addr}/v1/evals")).send().await.unwrap().json().await.unwrap();
    assert_eq!(ds["datasets"][0]["dataset"], "geo");
    assert_eq!(ds["datasets"][0]["fail"], 1);

    let cases: Value = http.get(format!("http://{addr}/v1/evals/geo")).send().await.unwrap().json().await.unwrap();
    let c = &cases["cases"][0];
    assert_eq!(c["input"]["messages"][0]["content"], "capital of France?");
    assert_eq!(c["reference"]["output"][0]["content"], "Lyon");
    assert_eq!(c["source"]["event"], call);
    assert_eq!(c["note"], "must say Paris");

    let rm: Value = http
        .delete(format!("http://{addr}/v1/evals/geo?id={}", c["id"].as_str().unwrap()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rm["removed"], 1);
    let ds: Value = http.get(format!("http://{addr}/v1/evals")).send().await.unwrap().json().await.unwrap();
    assert!(ds["datasets"].as_array().unwrap().is_empty());
}

/// Phones on Wi-Fi: off until turned on, events only, the session's token on every request, and
/// gone (with its token) when turned off.
#[tokio::test]
async fn phones_listener_is_opt_in_token_bound_and_events_only() {
    let addr = start().await;
    let c = client();
    let base = format!("http://{addr}");
    let off: Value = c.get(format!("{base}/v1/devices")).send().await.unwrap().json().await.unwrap();
    assert_eq!(off["enabled"], false);
    // Programs on this machine only: without X-Glint the switch is refused.
    let page = reqwest::Client::new().post(format!("{base}/v1/devices")).json(&json!({"enabled": true})).send().await.unwrap();
    assert_eq!(page.status(), 403);

    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let on: Value = c.post(format!("{base}/v1/devices")).json(&json!({"enabled": true, "port": port})).send().await.unwrap().json().await.unwrap();
    assert_eq!(on["enabled"], true);
    let token = on["token"].as_str().unwrap().to_owned();
    assert_eq!(token.len(), 32);
    let info: Value = c.get(format!("{base}/v1/info")).send().await.unwrap().json().await.unwrap();
    assert_eq!(info["devices"]["enabled"], true);
    assert!(info["devices"].get("token").is_none(), "{info}");

    // As a phone would: by IP, with no Glint client headers of its own.
    let phone = reqwest::Client::new();
    let url = format!("http://127.0.0.1:{port}/v1/events");
    let event = json!([{"kind": "core.value", "payload": {"value": "from a phone"}}]);
    let no_token = phone.post(&url).header("x-glint", "1").json(&event).send().await.unwrap();
    assert_eq!(no_token.status(), 401);
    let wrong = phone.post(&url).header("x-glint", "1").header("x-glint-token", "0".repeat(32)).json(&event).send().await.unwrap();
    assert_eq!(wrong.status(), 401);
    let no_header = phone.post(&url).header("x-glint-token", &token).json(&event).send().await.unwrap();
    assert_eq!(no_header.status(), 401);
    let ok = phone.post(&url).header("x-glint", "1").header("x-glint-token", &token).json(&event).send().await.unwrap();
    assert_eq!(ok.status(), 202);
    let read = phone.get(&url).header("x-glint", "1").header("x-glint-token", &token).send().await.unwrap();
    assert_eq!(read.status(), 403);
    let settings = phone.get(format!("http://127.0.0.1:{port}/v1/settings")).header("x-glint", "1").header("x-glint-token", &token).send().await.unwrap();
    assert_eq!(settings.status(), 403);
    let lan = phone.post(&url).header("host", format!("192.168.1.20:{port}")).header("x-glint", "1").header("x-glint-token", &token).json(&event).send().await.unwrap();
    assert_eq!(lan.status(), 202, "a phone names this machine by its LAN address");

    let st: Value = c.get(format!("{base}/v1/devices")).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["accepted"], 2);
    let off: Value = c.post(format!("{base}/v1/devices")).json(&json!({"enabled": false})).send().await.unwrap().json().await.unwrap();
    assert_eq!(off["enabled"], false);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(phone.post(&url).header("x-glint", "1").header("x-glint-token", &token).json(&event).send().await.is_err(), "stopped listening");
}

/// A plain OpenTelemetry exporter on the main port: no `X-Glint`, gzip, JSON.
#[tokio::test]
async fn otlp_exporters_reach_the_main_port_without_the_header() {
    use std::io::Write;
    let addr = start().await;
    let plain = reqwest::Client::new();
    let body = serde_json::to_vec(&json!({ "resourceSpans": [{
        "resource": { "attributes": [
            { "key": "service.name", "value": { "stringValue": "orders" } },
            { "key": "telemetry.sdk.language", "value": { "stringValue": "go" } }
        ]},
        "scopeSpans": [{ "spans": [{
            "traceId": "0af7651916cd43dd8448eb211c80319c", "spanId": "b7ad6b7169203331", "name": "GET /orders/{id}", "kind": 2,
            "startTimeUnixNano": "1795770000000000000", "endTimeUnixNano": "1795770000120000000",
            "attributes": [
                { "key": "http.request.method", "value": { "stringValue": "GET" } },
                { "key": "http.route", "value": { "stringValue": "/orders/{id}" } },
                { "key": "http.response.status_code", "value": { "intValue": "500" } }
            ],
            "status": { "code": 2 }
        }]}]
    }]}))
    .unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&body).unwrap();
    let zipped = gz.finish().unwrap();
    let url = format!("http://{addr}/v1/traces");
    let res = plain.post(&url).header("content-type", "application/json").header("content-encoding", "gzip").body(zipped).send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.text().await.unwrap(), "{}");

    let runs: Value = client().get(format!("http://{addr}/v1/runs")).send().await.unwrap().json().await.unwrap();
    let run = &runs["runs"][0];
    assert_eq!((run["run"].as_str(), run["name"].as_str()), (Some("otel-0af7651916cd43dd8448eb211c80319c"), Some("GET /orders/{id} → 500")));
    assert_eq!(run["project"], "orders");

    // Metrics are acknowledged and dropped.
    let m = plain.post(format!("http://{addr}/v1/metrics")).header("content-type", "application/x-protobuf").body(vec![]).send().await.unwrap();
    assert_eq!(m.status(), 200);

    // Never from a page: an Origin, a browser's Sec-Fetch header, or a content type a form can send.
    let page = plain.post(&url).header("content-type", "application/json").header("origin", "http://localhost:5173").body(body.clone()).send().await.unwrap();
    assert_eq!(page.status(), 403);
    let fetch = plain.post(&url).header("content-type", "application/x-protobuf").header("sec-fetch-mode", "no-cors").body(vec![]).send().await.unwrap();
    assert_eq!(fetch.status(), 403);
    let form = plain.post(&url).header("content-type", "text/plain").body(body).send().await.unwrap();
    assert_eq!(form.status(), 403);
}

/// A container or phone may name any file in an event; glintd shows it only when it is code in a
/// git checkout here, never something like ~/.ssh. Events from this machine are not limited.
#[tokio::test]
async fn source_for_events_from_other_machines_stays_in_git_checkouts() {
    let store = SqliteStore::open_in_memory().unwrap();
    let (hub, _writer) = Hub::start(Arc::new(store), HubConfig::default());
    let main = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = main.local_addr().unwrap();
    tokio::spawn(glint_server::serve(main, hub.clone(), glint_server::Options::default(), std::future::pending()));
    let remote = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let raddr = remote.local_addr().unwrap();
    tokio::spawn(glint_server::serve_remote(remote, hub, std::future::pending()));

    let dir = std::env::temp_dir().join(format!("glint-source-{}", std::process::id()));
    let repo = dir.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join(".git/config"), "[core]\n").unwrap();
    std::fs::write(repo.join("app.py"), "x = 1\n").unwrap();
    std::fs::write(dir.join("secret.txt"), "key\n").unwrap();

    let send = |base: SocketAddr, file: std::path::PathBuf| async move {
        let body = json!({"kind": "core.log", "payload": {"message": "m"}, "origin": {"file": file, "line": 1}});
        let res: Value = reqwest::Client::new().post(format!("http://{base}/v1/events")).json(&body).send().await.unwrap().json().await.unwrap();
        res["ids"][0].as_str().unwrap().to_owned()
    };
    let source = |id: String| async move { client().get(format!("http://{addr}/v1/source?event={id}")).send().await.unwrap().status().as_u16() };

    assert_eq!(source(send(raddr, repo.join("app.py")).await).await, 200);
    assert_eq!(source(send(raddr, dir.join("secret.txt")).await).await, 404);
    assert_eq!(source(send(raddr, repo.join(".git/config")).await).await, 404);
    assert_eq!(source(send(addr, dir.join("secret.txt")).await).await, 200);
    let _ = std::fs::remove_dir_all(&dir);
}
