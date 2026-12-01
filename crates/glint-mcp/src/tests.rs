use std::sync::Arc;
use std::time::Duration;

use glint_core::{Hub, HubConfig, PauseState, Resolution};
use glint_protocol::{BodyFormat, parse_body};
use glint_store_sqlite::SqliteStore;
use serde_json::{Value, json};

use super::*;

async fn server() -> (McpServer, Hub) {
    let (hub, _w) = Hub::start(Arc::new(SqliteStore::open_in_memory().unwrap()), HubConfig::default());
    (McpServer::new(hub.clone()), hub)
}

async fn put(hub: &Hub, body: &str) {
    let inc = parse_body(body.as_bytes(), BodyFormat::Json).unwrap().into_iter().map(Result::unwrap).collect();
    let events = hub.normalise(inc);
    hub.submit(events).await.unwrap();
}

async fn call(s: &McpServer, name: &str, args: Value) -> (String, bool) {
    let r = s
        .handle(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}}))
        .await
        .unwrap();
    let res = &r["result"];
    (res["content"][0]["text"].as_str().unwrap().to_owned(), res["isError"] == true)
}

#[tokio::test]
async fn handshake_and_listing() {
    let (s, _) = server().await;
    let r = s
        .handle(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}}))
        .await
        .unwrap();
    assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(r["result"]["serverInfo"]["name"], "glint");
    let r = s.handle(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}})).await.unwrap();
    assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);

    assert!(s.handle(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await.is_none());
    let tools = s.handle(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).await.unwrap();
    let names: Vec<_> = tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 10, "{names:?}");
    assert!(names.contains(&"glint_problems") && names.contains(&"glint_fragile"));
    assert!(names.contains(&"glint_last_error") && names.contains(&"glint_llm"));
    assert!(!names.contains(&"glint_resume") && !names.contains(&"glint_event"), "folded into glint_pauses and glint_events");
    for t in tools["result"]["tools"].as_array().unwrap() {
        assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
        // Agents pick a tool by its first sentence: it says when to call it.
        assert!(t["description"].as_str().unwrap().starts_with("Call this "), "{}", t["name"]);
    }
    // The whole list stays small: it is paid for in every session.
    assert!(tools["result"]["tools"].to_string().len() < 8500, "{}", tools["result"]["tools"].to_string().len());

    let err = s.handle(json!({"jsonrpc": "2.0", "id": 3, "method": "nope"})).await.unwrap();
    assert_eq!(err["error"]["code"], -32601);
    let batch = s.handle(json!([{"jsonrpc": "2.0", "id": 4, "method": "ping"}, {"jsonrpc": "2.0", "method": "notifications/x"}])).await.unwrap();
    assert_eq!(batch.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn events_runs_and_last_error() {
    let (s, hub) = server().await;
    put(&hub, r#"[
        {"kind":"core.log","payload":{"message":"GET /cart"},"run":"req-1","project":"shop"},
        {"kind":"sql.query","payload":{"sql":"select * from carts where id = ?","duration_ms":2.1},"run":"req-1","project":"shop"},
        {"kind":"core.exception","payload":{"class":"TypeError","message":"total is undefined",
          "frames":[{"file":"/srv/shop/src/cart.ts","line":88,"fn":"renderTotal"},{"file":"/srv/shop/node_modules/x/i.js","line":1,"vendor":true}]},
         "run":"req-1","project":"shop","origin":{"file":"/srv/shop/src/cart.ts","line":88}},
        {"kind":"core.log","payload":{"message":"other"},"run":"req-2","project":"blog"}
    ]"#)
    .await;

    let (text, err) = call(&s, "glint_events", json!({"project": "shop"})).await;
    assert!(!err);
    assert_eq!(text.lines().filter(|l| l.contains(" core.") || l.contains(" sql.")).count(), 3);
    assert!(text.contains("select * from carts where id = ? (2.1 ms)"));
    assert!(text.contains("newest id:"));

    let (text, _) = call(&s, "glint_events", json!({"kind": "core.exception", "project": "*"})).await;
    assert!(text.starts_with("Project: all (as asked)\n"), "{text}");
    assert!(text.contains("TypeError: total is undefined @ renderTotal"));

    let (text, _) = call(&s, "glint_runs", json!({})).await;
    assert!(text.starts_with("Project: all (this agent's project is unknown"), "{text}");
    let rows: Vec<_> = text.lines().skip(2).collect();
    assert!(rows[0].starts_with("req-2 · script · blog"), "{text}");
    assert!(rows[1].starts_with("req-1 · request · shop") && rows[1].contains(" · 3 · 1 · "), "{text}");

    let (text, _) = call(&s, "glint_last_error", json!({"project": "shop"})).await;
    assert!(text.starts_with("Project: shop (as asked)\n"), "{text}");
    assert!(text.contains("TypeError: total is undefined"));
    assert!(text.contains("at renderTotal (…/shop/src/cart.ts:88)"));
    assert!(text.contains("[vendor]"));
    assert!(text.contains("What happened before it in this run (2 events)"));
    assert!(text.contains("GET /cart"));
    assert!(!text.contains("other"), "context must stay within the run");

    let id = text.lines().nth(1).unwrap().split_whitespace().nth(2).unwrap().to_owned();
    let (full, _) = call(&s, "glint_events", json!({"id": id, "max_chars": 200})).await;
    assert!(full.contains("truncated at 200 chars"));
    let (_, err) = call(&s, "glint_events", json!({"id": "missing"})).await;
    assert!(err);
}

/// With no open failure in its project, `glint_last_error` says where the one the agent expects
/// may be: counted as expected by a passing test run, or in another project (issue #12).
#[tokio::test]
async fn last_error_points_at_hidden_and_other_failures() {
    let (s, hub) = server().await;
    let started = chrono::Utc::now() - chrono::Duration::seconds(5);
    put(&hub, r#"[
        {"kind":"core.exception","payload":{"class":"Error","message":"mock upstream answered 500"},"run":"t-1","project":"shop"},
        {"kind":"core.exception","payload":{"class":"TypeError","message":"bad"},"run":"web-1","project":"html"}
    ]"#)
    .await;
    let at = |d: chrono::DateTime<chrono::Utc>| d.to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
    let t = glint_core::TestRun { id: "cc-t1".into(), project: "shop".into(), command: "npm test | tail".into(), started: at(started), ended: at(chrono::Utc::now() + chrono::Duration::seconds(1)), ..Default::default() };
    assert_eq!(hub.passed_test(t).await.unwrap(), 1);
    let (text, _) = call(&s, "glint_last_error", json!({"project": "shop"})).await;
    assert!(text.contains("No program failures recorded"), "{text}");
    assert!(text.contains("counted as expected") && text.contains("Error: mock upstream answered 500"), "{text}");
    assert!(text.contains("project html") && text.contains("project=\"html\""), "{text}");
}

#[tokio::test]
async fn problems_group_failures_and_agent_tool_errors_are_not_failures() {
    let (s, hub) = server().await;
    for i in 0..4 {
        put(&hub, &format!(r#"{{"kind":"core.exception","payload":{{"class":"KeyError","message":"'sku{i}'"}},"run":"r{i}","project":"shop","origin":{{"file":"/srv/shop/app.py","line":42,"fn":"total"}}}}"#)).await;
    }
    put(&hub, r#"{"kind":"agent.tool_result","payload":{"tool":"Bash","error":"exit 1"},"meta":{"level":"error"},"origin":{"lang":"agent"},"run":"sess","project":"shop"}"#).await;

    let (text, _) = call(&s, "glint_last_error", json!({"project": "shop"})).await;
    assert!(text.contains("KeyError: 'sku3'"), "the agent's failed Bash call is newer but not a failure: {text}");
    assert!(text.contains("the same problem happened 4 times in 4 runs"), "{text}");

    let (text, _) = call(&s, "glint_problems", json!({"project": "shop"})).await;
    let rows: Vec<_> = text.lines().filter(|l| l.starts_with("- ")).collect();
    assert_eq!(rows.len(), 1, "{text}");
    assert!(rows[0].contains("KeyError: 'sku3' · 4× · 4 runs") && rows[0].contains("/srv/shop/app.py:42"), "{text}");

    let (text, _) = call(&s, "glint_runs", json!({"project": "shop"})).await;
    assert!(!text.contains("sess"), "agent sessions are not program runs: {text}");
}

#[tokio::test]
async fn wait_for_sees_only_new_matching_events() {
    let (s, hub) = server().await;
    put(&hub, r#"{"kind":"core.log","payload":{"message":"old"}}"#).await;
    let h = hub.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        put(&h, r#"[{"kind":"core.log","payload":{"message":"noise"}},{"kind":"core.value","payload":{"value":"fresh"}}]"#).await;
    });
    let (text, err) = call(&s, "glint_wait_for", json!({"kind": "core.value", "timeout_s": 5})).await;
    assert!(!err);
    assert!(text.contains("Arrived after the call") && text.contains("fresh") && !text.contains("old"), "{text}");

    let (text, _) = call(&s, "glint_wait_for", json!({"kind": "core.value", "lookback_s": 0, "timeout_s": 1})).await;
    assert!(text.ends_with("No matching event: searched only new events (lookback_s=0), then waited 1 s."), "{text}");
}

#[tokio::test]
async fn wait_for_finds_what_happened_just_before_the_call() {
    let (s, hub) = server().await;
    put(&hub, r#"{"kind":"core.value","payload":{"value":"early"},"meta":{"label":"marker"}}"#).await;
    // The default lookback sees it, and says which window it searched.
    let (text, _) = call(&s, "glint_wait_for", json!({"q": "marker", "timeout_s": 1})).await;
    assert!(text.contains("Found in the 10 s before the call") && text.contains("early"), "{text}");
    // lookback_s=0 waits only for new ones.
    let (text, _) = call(&s, "glint_wait_for", json!({"q": "marker", "lookback_s": 0, "timeout_s": 1})).await;
    assert!(text.contains("No matching event"), "{text}");
    // after=<id> searches everything stored after that event, however old.
    put(&hub, r#"{"id":"CUT","kind":"core.log","payload":{"message":"cut"}}"#).await;
    put(&hub, r#"{"kind":"core.value","payload":{"value":"later"},"meta":{"label":"marker"}}"#).await;
    let (text, _) = call(&s, "glint_wait_for", json!({"q": "marker", "after": "CUT", "lookback_s": 0, "timeout_s": 1})).await;
    assert!(text.contains("Found in stored events after CUT") && text.contains("later") && !text.contains("early"), "{text}");
}

#[tokio::test]
async fn tools_read_the_callers_project_and_say_so() {
    let (s, hub) = server().await;
    put(&hub, r#"[
        {"kind":"core.exception","payload":{"class":"ShopError","message":"in shop"},"run":"a","project":"shop"},
        {"kind":"core.exception","payload":{"class":"BlogError","message":"in blog"},"run":"b","project":"blog"}
    ]"#)
    .await;
    let ask = |caller: Caller| {
        let s = s.clone();
        async move {
            let r = s
                .handle_from(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "glint_last_error", "arguments": {}}}), &caller)
                .await;
            r.reply.unwrap()["result"]["content"][0]["text"].as_str().unwrap().to_owned()
        }
    };
    // Named by the connection (glint mcp's X-Glint-Project, or /mcp?project=).
    let t = ask(Caller { session: None, project: Some("shop".into()), root: None }).await;
    assert!(t.starts_with("Project: shop (named by the connection)") && t.contains("ShopError") && !t.contains("BlogError"), "{t}");
    let t = ask(Caller { session: None, project: Some("blog".into()), root: None }).await;
    assert!(t.contains("BlogError") && !t.contains("ShopError"), "{t}");
    // Unknown, with two projects: no mixing, a list instead.
    let t = ask(Caller::default()).await;
    assert!(t.contains("does not know which project") && t.contains("- shop · ") && t.contains("- blog · "), "{t}");
    assert!(!t.contains("Error:"), "{t}");
    // An explicit argument wins over the connection's project.
    let (t, _) = call(&s, "glint_events", json!({"project": "blog"})).await;
    assert!(t.starts_with("Project: blog (as asked)") && t.contains("in blog") && !t.contains("in shop"), "{t}");
}

#[tokio::test]
async fn workspace_roots_scope_an_http_session() {
    let (s, hub) = server().await;
    put(&hub, r#"[
        {"kind":"core.exception","payload":{"class":"ShopError","message":"in shop"},"run":"a","project":"shop"},
        {"kind":"core.exception","payload":{"class":"BlogError","message":"in blog"},"run":"b","project":"blog"}
    ]"#)
    .await;
    let caller = Caller { session: Some("glint-1-claude-code".into()), project: None, root: None };
    let msg = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "glint_last_error", "arguments": {}}});
    assert!(s.wants_roots(&msg, &caller));
    let (ask, answered) = s.roots_request("glint-1-claude-code");
    assert_eq!(ask["method"], "roots/list");
    assert!(!s.wants_roots(&msg, &caller), "asked once per session");
    // The client answers with its workspace: a folder named blog (no .git), with a space escaped.
    let dir = std::env::temp_dir().join(format!("glint roots {}", std::process::id())).join("blog");
    std::fs::create_dir_all(&dir).unwrap();
    let uri = format!("file://{}", dir.display().to_string().replace(' ', "%20"));
    let r = s.handle_from(json!({"jsonrpc": "2.0", "id": ask["id"], "result": {"roots": [{"uri": uri, "name": "blog"}]}}), &caller).await;
    assert!(r.reply.is_none(), "a response gets no reply");
    answered.await.unwrap();
    let t = s.handle_from(msg.clone(), &caller).await.reply.unwrap()["result"]["content"][0]["text"].as_str().unwrap().to_owned();
    assert!(t.starts_with("Project: blog (the agent's workspace ") && t.contains("BlogError") && !t.contains("ShopError"), "{t}");
    // The client says its roots changed: asked again on the next call.
    s.handle_from(json!({"jsonrpc": "2.0", "method": "notifications/roots/list_changed"}), &caller).await;
    assert!(s.wants_roots(&msg, &caller));
    // A call that names a project, or a connection that does, needs no roots.
    assert!(!s.wants_roots(&json!({"method": "tools/call", "params": {"arguments": {"project": "x"}}}), &caller));
    assert!(!s.wants_roots(&msg, &Caller { session: Some("s2".into()), project: Some("x".into()), root: None }));
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn root_uris_become_paths() {
    assert_eq!(root_path("file:///Users/a%20b/shop").as_deref(), Some("/Users/a b/shop"));
    assert_eq!(root_path("file://localhost/srv/x").as_deref(), Some("/srv/x"));
    assert_eq!(root_path("file:///C:/work/app").as_deref(), Some("C:/work/app"));
    assert_eq!(root_path("https://x"), None);
}

#[tokio::test]
async fn expect_passes_on_markers_old_and_new_and_fails_on_a_crash() {
    let (s, hub) = server().await;
    // Sent just before asking (lookback), then the rest while it waits.
    put(&hub, r#"{"id":"A","kind":"core.value","payload":{"value":{"total":129.5}},"project":"shop","meta":{"label":"cart"}}"#).await;
    let h = hub.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        put(&h, r#"{"id":"B","kind":"core.value","payload":{"value":{"paid":true}},"project":"shop","meta":{"label":"order saved"}}"#).await;
    });
    let (text, err) = call(&s, "glint_wait_for", json!({"project": "shop", "timeout_s": 5, "expect": ["label:cart payload.value.total>0", "label:\"order saved\" payload.value.paid=true"]})).await;
    assert!(!err, "{text}");
    assert!(text.starts_with("Project: shop (as asked)\nPASS") && text.contains("— A") && text.contains("— B"), "{text}");

    let h = hub.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        put(&h, r#"{"kind":"core.exception","payload":{"class":"TypeError","message":"coupon is null","frames":[]},"project":"shop"}"#).await;
    });
    let (text, _) = call(&s, "glint_wait_for", json!({"project": "shop", "lookback_s": 0, "timeout_s": 5, "expect": ["label:\"never sent\""]})).await;
    assert!(text.contains("\nFAIL") && text.contains("TypeError: coupon is null"), "{text}");

    let (text, err) = call(&s, "glint_wait_for", json!({"expect": ["nonsense"]})).await;
    assert!(err && text.contains("expected"), "{text}");
}

#[tokio::test]
async fn pause_resume_through_tools() {
    let (s, hub) = server().await;
    put(&hub, r#"{"id":"P1","kind":"ctl.pause","payload":{"reason":"check the cart"},"run":"r","origin":{"file":"/a.php","line":3}}"#).await;
    let (text, _) = call(&s, "glint_pauses", json!({})).await;
    assert!(text.contains("P1 · ") && text.contains("check the cart") && text.contains("/a.php:3"));

    let (text, err) = call(&s, "glint_pauses", json!({"id": "P1", "value": {"discount": 5}})).await;
    assert!(!err, "{text}");
    assert_eq!(hub.control().state("P1"), PauseState::Resolved(Resolution::Continue { value: Some(json!({"discount": 5})) }));
    let (text, err) = call(&s, "glint_pauses", json!({"id": "P1"})).await;
    assert!(err && text.contains("already resolved"));
    assert_eq!(call(&s, "glint_pauses", json!({})).await.0, "No program is paused.");
}

#[tokio::test]
async fn annotate_show_clear() {
    let (s, hub) = server().await;
    put(&hub, r#"{"id":"E1","kind":"core.log","payload":{"message":"boom"},"project":"shop"}"#).await;
    let (_, err) = call(&s, "glint_show", json!({"id": "E1", "note": "root cause: null total", "color": "red"})).await;
    assert!(!err);
    let (_, err) = call(&s, "glint_show", json!({"id": "nope", "note": "x"})).await;
    assert!(err);
    let (text, _) = call(&s, "glint_show", json!({"format": "mermaid", "content": "graph TD; A-->B", "label": "flow"})).await;
    assert!(text.starts_with("Shown as "));
    let (_, err) = call(&s, "glint_show", json!({"format": "json", "content": "{bad"})).await;
    assert!(err);
    let (text, _) = call(&s, "glint_show", json!({"clear": true})).await;
    let cursor = text.split("after=").nth(1).unwrap().split_whitespace().next().unwrap().to_owned();
    put(&hub, r#"{"kind":"core.log","payload":{"message":"after clear"}}"#).await;
    let (text, _) = call(&s, "glint_events", json!({"after": cursor, "project": "*"})).await;
    assert!(text.contains("after clear") && !text.contains("boom"));

    let all = hub.query(glint_core::Query::default()).await.unwrap();
    let upd = all.iter().find(|e| e.kind == "core.update").unwrap();
    assert_eq!(upd.payload, json!({"target": "E1", "meta": {"note": "root cause: null total", "color": "red"}}));
    assert_eq!(upd.origin.lang.as_deref(), Some("agent"));
    assert!(all.iter().any(|e| e.kind == "core.mermaid" && e.meta.label.as_deref() == Some("flow")));
}

#[tokio::test]
async fn llm_calls_list_and_totals() {
    let (s, hub) = server().await;
    put(&hub, r#"[
        {"kind":"llm.call","payload":{"model":"claude-sonnet-5-5","usage":{"input":800,"output":60},"latency_ms":1200,"cost_usd":0.003,
          "messages":[{"role":"user","parts":[{"type":"text","content":"What is 2+2?"}]}],"output":[{"role":"assistant","parts":[{"type":"text","content":"4"}]}]}},
        {"kind":"llm.call","payload":{"model":"gpt-5","usage":{"input":20,"output":5},"latency_ms":400,"error":"rate limited","messages":[{"role":"user","content":"hi"}]},"meta":{"level":"error"}}
    ]"#)
    .await;
    let (text, err) = call(&s, "glint_llm", json!({})).await;
    assert!(!err);
    assert!(text.contains("claude-sonnet-5-5 800→60 tok 1200 ms $0.003 — What is 2+2? ⇒ 4"), "{text}");
    assert!(text.contains("gpt-5 20→5 tok 400 ms ERROR rate limited"));
    assert!(text.contains("Totals over 2 calls: 820 input + 65 output tokens, avg latency 800 ms, 1 errors, cost $0.0030"));
    let (text, _) = call(&s, "glint_llm", json!({"action": "calls", "model": "sonnet"})).await;
    assert!(text.contains("Totals over 1 calls"));
}

#[tokio::test]
async fn eval_candidates_add_list_export() {
    let (s, hub) = server().await;
    put(&hub, r#"[
        {"id":"01JEVAL0000000000000000001","kind":"llm.call","project":"shop","payload":{"model":"m1","messages":[{"role":"user","content":"ok question"}],"output":[{"role":"assistant","content":"fine"}],"stop_reason":["end_turn"]}},
        {"id":"01JEVAL0000000000000000002","kind":"llm.call","project":"shop","payload":{"model":"m1","messages":[{"role":"user","content":"long essay"}],"output":[{"role":"assistant","content":"Once upon"}],"stop_reason":["max_tokens"]}},
        {"id":"01JEVAL0000000000000000003","kind":"llm.call","project":"shop","payload":{"model":"m1","messages":[{"role":"user","content":"hi"}],"error":"rate limited"},"meta":{"level":"error"}},
        {"id":"01JEVAL0000000000000000004","kind":"llm.call","project":"shop","payload":{"model":"m1","messages":[{"role":"user","content":"capital of France?"}],"output":[{"role":"assistant","content":"Lyon"}]}}
    ]"#)
    .await;
    // The names before the list was folded still answer.
    let (_, err) = call(&s, "glint_annotate", json!({"id": "01JEVAL0000000000000000004", "note": "wrong city"})).await;
    assert!(!err);

    let (text, err) = call(&s, "glint_llm", json!({"action": "candidates", "project": "shop"})).await;
    assert!(!err, "{text}");
    assert!(text.contains("01JEVAL0000000000000000002") && text.contains("stopped: max_tokens"), "{text}");
    assert!(text.contains("error: rate limited"), "{text}");
    assert!(text.contains("note: wrong city"), "{text}");
    assert!(!text.contains("01JEVAL0000000000000000001"), "a clean call is no candidate: {text}");
    assert!(text.contains("3 candidates"), "{text}");

    let (text, err) = call(
        &s,
        "glint_llm",
        json!({"action": "add", "ids": ["01JEVAL0000000000000000004", "01JEVAL0000000000000000003", "nope"], "dataset": "geo", "label": "fail", "note": "must say Paris"}),
    )
    .await;
    assert!(!err, "{text}");
    assert!(text.contains("Saved 2 case(s) to geo. It has 2 now."), "{text}");
    assert!(text.contains("Skipped: nope: no such event"), "{text}");
    let (text, _) = call(&s, "glint_llm", json!({"action": "add", "ids": ["01JEVAL0000000000000000004"], "dataset": "geo"})).await;
    assert!(text.contains("Saved 0") && text.contains("1 already in geo"), "{text}");
    let (text, err) = call(&s, "glint_eval_add", json!({"ids": ["01JEVAL0000000000000000004"], "dataset": "../x"})).await;
    assert!(!err && text.contains("invalid dataset name"), "{text}");

    let (text, _) = call(&s, "glint_llm", json!({"action": "datasets"})).await;
    assert!(text.contains("- geo · 2 · 2 · 0"), "{text}");
    let (text, _) = call(&s, "glint_llm", json!({"action": "datasets", "dataset": "geo"})).await;
    assert!(text.contains("[fail] m1 — capital of France? ⇒ Lyon (note: must say Paris)"), "{text}");
    assert!(text.contains("ERROR rate limited"), "{text}");

    let (text, err) = call(&s, "glint_llm", json!({"action": "export", "dataset": "geo"})).await;
    assert!(!err);
    let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["input"]["messages"][0]["content"], "capital of France?");
    assert_eq!(lines[0]["reference"]["output"][0]["content"], "Lyon");
    assert_eq!(lines[0]["source"]["event"], "01JEVAL0000000000000000004");
    let (text, _) = call(&s, "glint_llm", json!({"action": "export", "dataset": "geo", "max_chars": 500})).await;
    assert!(text.contains("of 2 cases shown"), "{text}");
}

#[tokio::test]
async fn tool_calls_are_recorded_with_the_client_and_the_events_it_saw() {
    let (s, hub) = server().await;
    put(&hub, r#"[{"kind":"core.exception","payload":{"class":"E","message":"boom"},"run":"r1","project":"shop"}]"#).await;
    let init = s
        .handle_from(
            json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "clientInfo": {"name": "claude-code", "version": "2"}}}),
            &Caller::default(),
        )
        .await;
    let sid = init.session.expect("a session id for initialize");
    assert!(sid.ends_with("-claude-code"), "{sid}");
    let caller = Caller { session: Some(sid.clone()), project: Some("shop".into()), root: None };
    let r = s
        .handle_from(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "glint_last_error", "arguments": {}}}), &caller)
        .await;
    assert!(r.reply.is_some() && r.session.is_none());
    // Without the session (a client that drops it): still recorded, as an unknown agent.
    s.handle(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "glint_runs", "arguments": {}}})).await;

    let st = hub.agent_stats(1, None, 10).await.unwrap();
    let t = &st.totals;
    assert_eq!(t.calls, 2);
    assert_eq!(t.agents["claude-code"].calls, 1);
    assert_eq!(t.agents["claude-code"].sessions, 1);
    assert_eq!(t.agents["unknown"].calls, 1);
    assert_eq!((t.failures, t.read, t.read_in_time), (1, 1, 1));
    assert_eq!(t.calls_with_failures, 2, "glint_runs names the run's last event, the failure");
    let reads = hub.reads_in_run("r1".into()).await.unwrap();
    assert!(reads.iter().any(|r| r.agent == "claude-code" && r.via == "mcp"));
}

#[tokio::test]
async fn fragile_ranks_failing_files_in_a_few_lines() {
    let (s, hub) = server().await;
    put(&hub, r#"[
        {"kind":"core.exception","project":"shop","meta":{"level":"error"},"payload":{"class":"KeyError","message":"'EU-SE'","frames":[{"file":"/srv/shop/app/pricing.py","line":42,"fn":"Pricing.fee_for"},{"file":"/srv/shop/app/checkout.py","line":27,"fn":"post_checkout"}]}},
        {"kind":"core.exception","project":"shop","meta":{"level":"error"},"payload":{"class":"KeyError","message":"'EU-NO'","frames":[{"file":"/srv/shop/app/pricing.py","line":42,"fn":"Pricing.fee_for"}]}},
        {"kind":"core.log","project":"blog","payload":{"message":"hi"}}
    ]"#).await;
    let (t, err) = call(&s, "glint_fragile", json!({"project": "shop"})).await;
    assert!(!err, "{t}");
    assert!(t.starts_with("Project: shop (as asked)\nFragile spots in shop"), "{t}");
    assert!(t.contains("1. /srv/shop/app/pricing.py "), "{t}");
    assert!(t.contains("2 failures, last just now: KeyError: 'EU-"), "{t}");
    assert!(t.contains("in fee_for 2×"), "{t}");
    assert!(t.len() < 1200, "token-budgeted: {} bytes", t.len());
    let (t, _) = call(&s, "glint_fragile", json!({"project": "*"})).await;
    assert!(t.contains("per project"), "{t}");
    let (t, err) = call(&s, "glint_fragile", json!({"project": "shop", "tree": true})).await;
    assert!(!err, "{t}");
    assert!(t.contains("Fragile: 1 high, 1 medium, 0 low."), "{t}");
    assert!(t.contains("/srv/shop/app/ (2 files)\n  medium checkout.py "), "{t}");
    assert!(t.contains("\n  HIGH pricing.py 4.4 — 2 failures"), "{t}");
    let (t, _) = call(&s, "glint_callers", json!({"project": "shop"})).await;
    assert!(t.contains("Give symbol="), "{t}");
    let (t, err) = call(&s, "glint_callers", json!({"project": "shop", "symbol": "fee_for"})).await;
    assert!(!err && t.contains("no checkout of shop on this machine"), "{t}");
}

#[tokio::test]
async fn last_error_names_the_callers_of_the_failing_function() {
    let (s, hub) = server().await;
    let repo = std::env::temp_dir().join(format!("glint-mcp-code-{}", std::process::id())).join("shopcode");
    let _ = std::fs::remove_dir_all(&repo);
    for (p, t) in [
        ("services/shipping.mjs", "export function shippingFor(zone, kg) {\n  return zone.base + kg * zone.perKg;\n}\n"),
        ("routes/orders.mjs", "import { shippingFor } from '../services/shipping.mjs';\nexport function quote(o) {\n  return shippingFor(ZONES[o.country], o.kg);\n}\n"),
    ] {
        std::fs::create_dir_all(repo.join(p).parent().unwrap()).unwrap();
        std::fs::write(repo.join(p), t).unwrap();
    }
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let e = json!({"kind": "core.exception", "project": "shopcode", "payload": {"class": "TypeError", "message": "Cannot read properties of undefined (reading 'base')",
        "frames": [{"file": repo.join("services/shipping.mjs"), "line": 2, "fn": "shippingFor", "vars": {"zone": "undefined", "kg": "3"}}, {"file": repo.join("routes/orders.mjs"), "line": 3, "fn": "quote"}]}});
    put(&hub, &e.to_string()).await;
    // A debug build needs about a second for the first index; glint_last_error waits half of it.
    let mut text = String::new();
    for _ in 0..20 {
        text = call(&s, "glint_last_error", json!({"project": "shopcode"})).await.0;
        if text.contains("Code:") {
            break;
        }
    }
    assert!(text.contains("Code: shippingFor (services/shipping.mjs:1) is called from routes/orders.mjs:3 quote (on the stack)"), "{text}");
    assert!(text.contains("values at shipping.mjs:2  zone=undefined  kg=3\n"), "{text}");
    assert!(text.contains("`zone` came in as a parameter: routes/orders.mjs:3 passes `ZONES[o.country]`"), "{text}");
    let _ = std::fs::remove_dir_all(repo.parent().unwrap());
}

#[test]
fn instructions_are_a_short_contract() {
    let text = crate::INSTRUCTIONS;
    assert!(text.len() <= 1536, "instructions are {} bytes; keep them under 1.5 KB", text.len());
    for part in ["Recorded with no code", "Not seen:", "What to do:", "Do not:", "glint_last_error", "glint_wait_for"] {
        assert!(text.contains(part), "missing {part}");
    }
}

#[tokio::test]
async fn a_failed_run_is_compared_with_its_last_passing_run() {
    let (s, hub) = server().await;
    let run = |id: &str, t: &str, rows: u32, code: &str, fail: bool| {
        let mut v = vec![
            json!({"run": id, "project": "shop", "ts": format!("2026-11-29T10:{t}:00Z"), "kind": "sql.query", "payload": {"sql": "SELECT * FROM coupons WHERE code = ?", "bindings": [code], "rows": rows}}),
        ];
        if fail {
            v.push(json!({"run": id, "project": "shop", "ts": format!("2026-11-29T10:{t}:01Z"), "kind": "core.exception", "meta": {"level": "error"}, "payload": {"class": "KeyError", "message": "'total'", "frames": []}}));
        }
        v.push(json!({"run": id, "project": "shop", "ts": format!("2026-11-29T10:{t}:02Z"), "kind": "core.measure", "payload": {"name": "POST /checkout/7", "duration_ms": 20}}));
        serde_json::to_string(&v).unwrap()
    };
    put(&hub, &run("good", "00", 1, "summer", false)).await;
    put(&hub, &run("bad", "05", 0, "SUMMER", true)).await;
    let (text, err) = call(&s, "glint_runs", json!({"project": "shop", "diff": "bad"})).await;
    assert!(!err);
    assert!(text.starts_with("run bad (1 error, 10:05:00) vs the last passing run good (10:00:00), same request POST /checkout/:id\n"), "{text}");
    assert!(text.contains("sql SELECT * FROM coupons WHERE code = ?: 0 rows with [\"SUMMER\"], was 1 row with [\"summer\"]"), "{text}");
    let (last, _) = call(&s, "glint_last_error", json!({"project": "shop", "context": 0})).await;
    assert!(last.contains("differs from the last passing run (good): sql SELECT"), "{last}");
    let (none, _) = call(&s, "glint_runs", json!({"project": "shop", "diff": "nope"})).await;
    assert_eq!(none, "No run nope (glint_runs lists them).");
    let (f, _) = call(&s, "glint_problems", json!({"project": "shop", "kind": "findings"})).await;
    assert!(f.contains("No findings in the last 7 days"), "{f}");
}
