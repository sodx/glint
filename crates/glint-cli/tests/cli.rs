//! Runs the real `glint` binary against a real server on a random port.

use std::io::Write;
use std::net::SocketAddr;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use glint_core::{Hub, HubConfig};
use glint_store_sqlite::SqliteStore;
use serde_json::Value;

async fn start() -> SocketAddr {
    let store = SqliteStore::open_in_memory().unwrap();
    let (hub, _w) = Hub::start(Arc::new(store), HubConfig::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(glint_server::serve(listener, hub, glint_server::Options::default(), std::future::pending()));
    addr
}

fn glint(url: &str, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_glint"))
        .args(args)
        .env("GLINT_URL", url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn events(addr: SocketAddr, query: &str) -> Vec<Value> {
    let v: Value = ureq::get(&format!("http://{addr}/v1/events?{query}")).set("X-Glint", "1").call().unwrap().into_json().unwrap();
    v["events"].as_array().unwrap().clone()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_without_glints_mcp_server_is_told_how_to_add_it() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = bare_home("no-mcp");
    blocking(move || {
        let start = r#"{"hook_event_name":"SessionStart","session_id":"m1","cwd":"/a/shop"}"#;
        let out = glint_home(&url, &home, &[], &["hook"], start);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let text = v["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(text.contains("MCP server is not set up") && text.contains("claude mcp add --scope user --transport http glint"), "{text}");
        // With the server in ~/.claude.json: quiet again (nothing failed).
        std::fs::write(home.join(".claude.json"), r#"{"mcpServers":{"glint":{"type":"http","url":"x"}}}"#).unwrap();
        assert!(glint_home(&url, &home, &[], &["hook"], start).stdout.is_empty());
        let _ = std::fs::remove_dir_all(&home);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn send_values_and_kinds() {
    let addr = start().await;
    let url = format!("http://{addr}");
    blocking(move || {
        let out = glint(&url, &["send", "42", "{\"a\":1}", "hello", "--label", "cli", "--color", "green", "-p", "demo"], "");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let ids: Vec<_> = String::from_utf8(out.stdout).unwrap().lines().map(str::to_owned).collect();
        assert_eq!(ids.len(), 3);

        let got = events(addr, "kind=core.value");
        let vals: Vec<_> = got.iter().map(|e| e["payload"]["value"].clone()).collect();
        assert_eq!(vals, [serde_json::json!(42), serde_json::json!({"a": 1}), serde_json::json!("hello")]);
        assert_eq!(got[0]["meta"]["label"], "cli");
        assert_eq!(got[0]["meta"]["color"], "green");
        assert_eq!(got[0]["project"], "demo");
        assert_eq!(got[0]["origin"]["via"], "send");
        assert_eq!(got[0]["run"], got[2]["run"]);

        let out = glint(&url, &["send", "--kind", "sql.query", "-q"], "{\"sql\":\"select 1\",\"duration_ms\":2}\n");
        assert!(out.status.success());
        assert!(out.stdout.is_empty());
        assert_eq!(events(addr, "kind=sql.query")[0]["payload"]["sql"], "select 1");

        let out = glint(&url, &["send", "--envelope"], "{\"kind\":\"core.log\",\"payload\":{\"message\":\"env\"},\"meta\":{\"level\":\"warn\"}}");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(events(addr, "level=warn")[0]["payload"]["message"], "env");

        let out = glint(&url, &["send", "--kind", "nope", "1"], "");
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("invalid kind"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pipe_echoes_folds_and_classifies() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let input = concat!(
        "\u{1b}[32mServer listening on :3000\u{1b}[0m\n",
        "WARN slow request /orders 812ms\n",
        "TypeError: Cannot read properties of undefined\n",
        "    at renderTotal (/app/src/cart.ts:88:12)\n",
        "    at render (/app/src/app.ts:10:3)\n",
        "{\"level\":50,\"msg\":\"payment failed\",\"orderId\":7}\n",
        "{\"kind\":\"core.value\",\"payload\":{\"value\":1}}\n",
        "\n",
        "done\n",
    );
    blocking(move || {
        let out = glint(&url, &["pipe", "--label", "web"], input);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        // Output is passed through byte for byte, colors included.
        assert_eq!(String::from_utf8(out.stdout).unwrap(), input);

        let got = events(addr, "");
        let summary: Vec<(String, String, String)> = got
            .iter()
            .map(|e| {
                (
                    e["kind"].as_str().unwrap().to_owned(),
                    e["meta"]["level"].as_str().unwrap_or("-").to_owned(),
                    e["payload"]["message"].as_str().map(|m| m.lines().next().unwrap().to_owned()).unwrap_or_default(),
                )
            })
            .collect();
        let s = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
        assert_eq!(
            summary,
            [
                s("core.log", "-", "Server listening on :3000"),
                s("core.log", "warn", "WARN slow request /orders 812ms"),
                s("core.log", "error", "TypeError: Cannot read properties of undefined"),
                s("core.log", "error", "payment failed"),
                s("core.value", "-", ""),
                s("core.log", "-", "done"),
            ]
        );
        assert_eq!(got[2]["payload"]["message"].as_str().unwrap().lines().count(), 3, "stack trace folded");
        assert_eq!(got[3]["payload"]["fields"]["orderId"], 7);
        assert_eq!(got[0]["meta"]["label"], "web");
        assert!(got.iter().all(|e| e["run"] == got[0]["run"]));
    })
    .await;
}

#[test]
fn pipe_keeps_flowing_when_glint_is_down() {
    // Nothing listens on port 9 (discard) on a dev machine.
    let out = glint("http://127.0.0.1:9", &["pipe"], "one\ntwo\n");
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "one\ntwo\n");
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("cannot send"), "{err}");
    assert!(err.contains("2 lines were not sent"), "{err}");
}

#[test]
fn send_fails_loudly_when_glint_is_down() {
    let out = glint("http://127.0.0.1:9", &["send", "1"], "");
    assert!(!out.status.success());
    assert!(String::from_utf8(out.stderr).unwrap().contains("Is glintd running?"));
}

#[test]
fn hook_is_silent_and_succeeds_when_glint_is_down() {
    let started = std::time::Instant::now();
    let out = glint("http://127.0.0.1:9", &["hook"], r#"{"hook_event_name":"PreToolUse","session_id":"s"}"#);
    assert!(out.status.success());
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
}

#[tokio::test(flavor = "multi_thread")]
async fn hook_forwards_to_glint() {
    let addr = start().await;
    let url = format!("http://{addr}");
    blocking(move || {
        let out = glint(&url, &["hook"], r#"{"hook_event_name":"UserPromptSubmit","session_id":"s1","cwd":"/a/shop","prompt":"hi"}"#);
        assert!(out.status.success() && out.stdout.is_empty());
        let got = events(addr, "kind=agent.step");
        assert_eq!(got[0]["payload"]["input"], "hi");
    })
    .await;
}

/// Runs `glint` with a sandbox HOME (hook state, config) and extra environment.
fn glint_home(url: &str, home: &std::path::Path, env: &[(&str, &str)], args: &[&str], stdin: &str) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_glint"));
    cmd.args(args).env("GLINT_URL", url).env("HOME", home).env_remove("GLINT_CONFIG").env_remove("GLINT_AGENT_CONTEXT").env_remove("GLINT_STOP_GUARD");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn sandbox_home(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("glint-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // Every agent already has Glint's MCP server, as after setup: hooks then speak only of
    // failures (`bare_home` leaves it out).
    for dir in [".codex", ".gemini", ".cursor"] {
        std::fs::create_dir_all(d.join(dir)).unwrap();
    }
    let server = r#"{"mcpServers":{"glint":{"type":"http","url":"http://127.0.0.1:23600/mcp"}}}"#;
    for f in [".claude.json", ".gemini/settings.json", ".cursor/mcp.json"] {
        std::fs::write(d.join(f), server).unwrap();
    }
    std::fs::write(d.join(".codex/config.toml"), "[mcp_servers.glint]\ncommand = \"glint\"\n").unwrap();
    d
}

/// A home with no agent configuration at all.
fn bare_home(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("glint-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn post(addr: SocketAddr, body: Value) {
    ureq::post(&format!("http://{addr}/v1/events")).send_json(body).unwrap();
}

#[test]
fn session_start_says_nothing_when_glint_is_down() {
    let home = sandbox_home("down");
    for ev in [r#"{"hook_event_name":"SessionStart","session_id":"s","cwd":"/a/shop"}"#, r#"{"hook_event_name":"UserPromptSubmit","session_id":"s","cwd":"/a/shop","prompt":"x"}"#] {
        let out = glint_home("http://127.0.0.1:9", &home, &[], &["hook"], ev);
        assert!(out.status.success());
        assert!(out.stdout.is_empty(), "{}", String::from_utf8_lossy(&out.stdout));
    }
    std::fs::remove_dir_all(&home).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_guard_starts_counting_without_a_mark_and_counts_what_it_does_not_show() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = sandbox_home("guard");
    blocking(move || {
        let stop = r#"{"hook_event_name":"Stop","session_id":"g1","cwd":"/a/shop"}"#;
        post(addr, serde_json::json!({"kind": "core.log", "project": "shop", "payload": {"message": "before"}}));
        // No mark (SessionStart never ran): nothing to block on this turn, but counting starts.
        let out = glint_home(&url, &home, &[], &["hook"], stop);
        assert!(out.stdout.is_empty());
        assert!(home.join(".glint/hooks/g1.last").exists(), "the guard set its mark");

        let fails: Vec<Value> = (0..7)
            .map(|i| serde_json::json!({"kind": "core.exception", "project": "shop", "run": format!("r{i}"), "payload": {"class": "E", "message": format!("boom {i}")}}))
            .collect();
        post(addr, Value::Array(fails));
        let out = glint_home(&url, &home, &[], &["hook"], stop);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["decision"], "block");
        let reason = v["reason"].as_str().unwrap();
        assert!(reason.contains("recorded 7 failures"), "{reason}");
        assert!(reason.contains("boom 6") && reason.contains("boom 2") && !reason.contains("boom 1"), "{reason}");
        assert!(reason.contains("(2 more not shown; glint_problems project=shop groups them, glint_events project=shop level=error after="), "{reason}");
        // Reported once.
        let out = glint_home(&url, &home, &[], &["hook"], stop);
        assert!(out.stdout.is_empty());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_guard_hides_an_edited_failure_only_after_a_passing_rerun() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = sandbox_home("edited");
    blocking(move || {
        let stop = r#"{"hook_event_name":"Stop","session_id":"g2","cwd":"/a/shop"}"#;
        let file = home.join("app.py");
        let file_s = file.display().to_string();
        post(addr, serde_json::json!({"kind": "core.log", "project": "shop", "payload": {"message": "start"}}));
        glint_home(&url, &home, &[], &["hook"], r#"{"hook_event_name":"SessionStart","session_id":"g2","cwd":"/a/shop"}"#);

        // Failed 10 s ago, then the agent edited the file: possibly fixed, still listed.
        let past = (chrono::Utc::now() - chrono::Duration::seconds(10)).to_rfc3339();
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "run": "f1", "ts": past, "origin": {"file": file_s}, "payload": {"class": "KeyError", "message": "email"}}));
        std::fs::write(&file, "fixed").unwrap();
        let out = glint_home(&url, &home, &[], &["hook"], stop);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let reason = v["reason"].as_str().unwrap();
        assert!(reason.contains("KeyError: email") && reason.contains("possibly fixed"), "{reason}");

        // Same again, but a later run of the same file passed: not worth stopping for.
        let past = (chrono::Utc::now() - chrono::Duration::seconds(10)).to_rfc3339();
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "run": "f2", "ts": past, "origin": {"file": file_s}, "payload": {"class": "KeyError", "message": "again"}}));
        std::fs::write(&file, "fixed again").unwrap();
        post(addr, serde_json::json!({"kind": "core.log", "project": "shop", "run": "ok1", "origin": {"file": file_s}, "payload": {"message": "sent"}}));
        let out = glint_home(&url, &home, &[], &["hook"], stop);
        assert!(out.stdout.is_empty(), "{}", String::from_utf8_lossy(&out.stdout));

        // The fix went into another file (a caller): a passing rerun is enough.
        let caller = home.join("caller.py").display().to_string();
        let past = (chrono::Utc::now() - chrono::Duration::seconds(10)).to_rfc3339();
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "run": "f3", "ts": past, "origin": {"file": caller}, "payload": {"class": "KeyError", "message": "eur"}}));
        post(addr, serde_json::json!({"kind": "core.log", "project": "shop", "run": "ok2", "origin": {"file": caller}, "payload": {"message": "posted 6"}}));
        let out = glint_home(&url, &home, &[], &["hook"], stop);
        assert!(out.stdout.is_empty(), "{}", String::from_utf8_lossy(&out.stdout));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn prompts_mark_the_turn_even_with_agent_context_off() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = sandbox_home("ctxoff");
    blocking(move || {
        post(addr, serde_json::json!({"kind": "core.log", "project": "shop", "payload": {"message": "x"}}));
        let out = glint_home(&url, &home, &[("GLINT_AGENT_CONTEXT", "0")], &["hook"], r#"{"hook_event_name":"UserPromptSubmit","session_id":"g3","cwd":"/a/shop","prompt":"hi"}"#);
        assert!(out.stdout.is_empty());
        assert!(home.join(".glint/hooks/g3.last").exists());
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "payload": {"class": "E", "message": "in turn"}}));
        let out = glint_home(&url, &home, &[("GLINT_AGENT_CONTEXT", "0")], &["hook"], r#"{"hook_event_name":"Stop","session_id":"g3","cwd":"/a/shop"}"#);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(v["reason"].as_str().unwrap().contains("in turn"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_command_hears_what_failed_while_it_ran_and_the_stop_guard_still_does() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = sandbox_home("after-command");
    blocking(move || {
        let start = r#"{"hook_event_name":"SessionStart","session_id":"t1","cwd":"/a/shop"}"#;
        let bash = r#"{"hook_event_name":"PostToolUse","session_id":"t1","cwd":"/a/shop","tool_name":"Bash","tool_input":{"command":"php check.php"}}"#;
        let read = r#"{"hook_event_name":"PostToolUse","session_id":"t1","cwd":"/a/shop","tool_name":"Read","tool_input":{"file_path":"x"}}"#;
        post(addr, serde_json::json!({"kind": "core.log", "project": "shop", "payload": {"message": "before"}}));
        glint_home(&url, &home, &[], &["hook"], start);
        // Nothing failed: silent.
        assert!(glint_home(&url, &home, &[], &["hook"], bash).stdout.is_empty());

        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "run": "req1", "payload": {"class": "TypeError", "message": "discount(): Argument #1 must be of type array"}}));
        post(addr, serde_json::json!({"kind": "core.measure", "project": "shop", "run": "req1", "meta": {"level": "error"}, "payload": {"name": "GET /cart → 500", "status": 500}}));
        post(addr, serde_json::json!({"kind": "core.exception", "project": "other", "payload": {"class": "E", "message": "elsewhere"}}));
        // Only shell commands run programs.
        assert!(glint_home(&url, &home, &[], &["hook"], read).stdout.is_empty());
        let out = glint_home(&url, &home, &[], &["hook"], bash);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        let text = v["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(text.contains("a program failed while that command ran:") && text.contains("TypeError: discount()"), "{text}");
        assert!(!text.contains("elsewhere") && text.contains("glint_last_error"), "{text}");
        assert!(!text.contains("GET /cart") && !text.contains("failures)"), "the 500 is the TypeError, told once: {text}");
        // Told once; the same command running clean afterwards says the failure did not come back,
        // once.
        let again: Value = serde_json::from_slice(&glint_home(&url, &home, &[], &["hook"], bash).stdout).unwrap();
        let again = again["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(again.contains("did not happen again") && again.contains("TypeError: discount()"), "{again}");
        assert!(glint_home(&url, &home, &[], &["hook"], bash).stdout.is_empty());
        // The Stop guard counts from the turn's start, not from the last command.
        let out = glint_home(&url, &home, &[], &["hook"], r#"{"hook_event_name":"Stop","session_id":"t1","cwd":"/a/shop"}"#);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["decision"], "block");
        // Settings can turn agent context off.
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "payload": {"class": "E", "message": "again"}}));
        assert!(glint_home(&url, &home, &[("GLINT_AGENT_CONTEXT", "0")], &["hook"], bash).stdout.is_empty());
    })
    .await;
    let _ = std::fs::remove_dir_all(sandbox_home("after-command"));
}

#[tokio::test(flavor = "multi_thread")]
async fn failures_inside_a_passing_test_run_are_expected_and_only_new_ones_are_told() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = sandbox_home("green");
    blocking(move || {
        let hook = |event: &str, id: &str, cmd: &str| {
            let body = serde_json::json!({"hook_event_name": event, "session_id": "t9", "cwd": "/a/shop", "tool_name": "Bash", "tool_use_id": id, "tool_input": {"command": cmd}, "tool_response": {"stdout": "ok", "interrupted": false}});
            let out = glint_home(&url, &home, &[], &["hook"], &body.to_string());
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let text = |out: &str| serde_json::from_str::<Value>(out).map(|v| v["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or("").to_owned()).unwrap_or_default();
        post(addr, serde_json::json!({"kind": "core.log", "project": "shop", "payload": {"message": "before"}}));
        glint_home(&url, &home, &[], &["hook"], r#"{"hook_event_name":"SessionStart","session_id":"t9","cwd":"/a/shop"}"#);
        assert!(hook("PostToolUse", "tu0", "ls").is_empty());

        // A mock answering 500 inside a passing test run: one short line, as it is new.
        hook("PreToolUse", "tu1", "npm test");
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "run": "w1", "payload": {"class": "Error", "message": "mock upstream answered 500"}}));
        let out = text(&hook("PostToolUse", "tu1", "npm test"));
        assert!(out.starts_with("Tests passed, but 1 new failure inside: Error: mock upstream answered 500") && out.len() < 200, "{out}");
        assert!(!out.contains("a program failed"), "{out}");
        // Out of the status line and Problems, listed on the test run.
        assert!(events(addr, "level=error&failures=true").is_empty());
        let probs: Value = ureq::get(&format!("{url}/v1/problems?project=shop")).set("X-Glint", "1").call().unwrap().into_json().unwrap();
        assert_eq!(probs["problems"].as_array().unwrap().len(), 0);
        let tests: Value = ureq::get(&format!("{url}/v1/tests?project=shop")).set("X-Glint", "1").call().unwrap().into_json().unwrap();
        assert_eq!(tests["tests"][0]["command"], "npm test");
        assert_eq!(tests["tests"][0]["failures"][0]["new"], true);
        assert_eq!(tests["tests"][0]["runs"], serde_json::json!(["w1"]));
        let runs: Value = ureq::get(&format!("{url}/v1/runs?project=shop")).set("X-Glint", "1").call().unwrap().into_json().unwrap();
        let w1 = runs["runs"].as_array().unwrap().iter().find(|r| r["run"] == "w1").unwrap().clone();
        assert_eq!((w1["errors"].as_u64(), w1["expected"].as_u64()), (Some(0), Some(1)));

        // The same failure in the next passing run is not new: nothing to say.
        hook("PreToolUse", "tu2", "npm test");
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "run": "w2", "payload": {"class": "Error", "message": "mock upstream answered 500"}}));
        assert!(hook("PostToolUse", "tu2", "npm test").is_empty());
        let t2: Value = ureq::get(&format!("{url}/v1/tests?id=cc-t9-tu2")).set("X-Glint", "1").call().unwrap().into_json().unwrap();
        assert_eq!(t2["tests"][0]["failures"][0]["new"], false);

        // A failing test run keeps its failures as they are.
        hook("PreToolUse", "tu3", "npm test");
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "run": "w3", "payload": {"class": "Error", "message": "real bug"}}));
        let out = text(&hook("PostToolUseFailure", "tu3", "npm test"));
        assert!(out.contains("a program failed") && out.contains("real bug"), "{out}");
        assert_eq!(events(addr, "level=error&failures=true").len(), 1);
        // The Stop guard is about the real one only.
        let out = glint_home(&url, &home, &[], &["hook"], r#"{"hook_event_name":"Stop","session_id":"t9","cwd":"/a/shop"}"#);
        let reason = serde_json::from_slice::<Value>(&out.stdout).unwrap()["reason"].as_str().unwrap().to_owned();
        assert!(reason.contains("real bug") && !reason.contains("mock upstream"), "{reason}");

        // A failed test whose command still looked green (`| tail` hides the exit code): the test
        // runner's own failure and its summary say otherwise, so they stay open (issue #12).
        hook("PreToolUse", "tu4", "vendor/bin/pest tests/CartTest.php | tail -5");
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "run": "w4", "meta": {"level": "error", "label": "test failed"}, "payload": {"class": "AssertionError", "message": "Failed asserting that 2 is identical to 3.", "test": {"name": "CartTest::total", "runner": "pest"}}}));
        post(addr, serde_json::json!({"kind": "core.measure", "project": "shop", "run": "w4", "payload": {"name": "pest: 1 failed in 0.2 s", "duration_ms": 200, "test": {"runner": "pest", "failed": 1, "errors": 0, "passed": 0, "skipped": 0}}}));
        hook("PostToolUse", "tu4", "vendor/bin/pest tests/CartTest.php | tail -5");
        let open = events(addr, "level=error&failures=true");
        assert!(open.iter().any(|e| e["payload"]["message"] == "Failed asserting that 2 is identical to 3."), "{open:?}");
    })
    .await;
    let _ = std::fs::remove_dir_all(sandbox_home("green"));
}

#[tokio::test(flavor = "multi_thread")]
async fn hooks_leave_out_failures_from_another_checkout_of_the_same_repository() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = sandbox_home("worktrees");
    // Two checkouts of one repository: the main one and a linked worktree (its .git is a file).
    let main = home.join("src/shop");
    let other = home.join("src/shop/.claude/worktrees/feat");
    std::fs::create_dir_all(main.join(".git")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join(".git"), format!("gitdir: {}/.git/worktrees/feat\n", main.display())).unwrap();
    std::fs::create_dir_all(main.join(".git/worktrees/feat")).unwrap();
    let (main_s, other_s) = (main.display().to_string(), other.display().to_string());
    blocking(move || {
        let cwd = serde_json::to_string(&main_s).unwrap();
        let start = format!(r#"{{"hook_event_name":"SessionStart","session_id":"w1","cwd":{cwd}}}"#);
        let bash = format!(r#"{{"hook_event_name":"PostToolUse","session_id":"w1","cwd":{cwd},"tool_name":"Bash","tool_input":{{"command":"npm test"}}}}"#);
        let stop = format!(r#"{{"hook_event_name":"Stop","session_id":"w1","cwd":{cwd}}}"#);
        post(addr, serde_json::json!({"kind": "core.log", "project": "shop", "payload": {"message": "before"}}));
        glint_home(&url, &home, &[], &["hook"], &start);
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "origin": {"file": format!("{other_s}/gallery.mjs"), "line": 39}, "payload": {"class": "Error", "message": "another agent's"}}));
        assert!(glint_home(&url, &home, &[], &["hook"], &bash).stdout.is_empty(), "a sibling worktree's failure is not this command's");
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "origin": {"file": format!("{main_s}/app.js"), "line": 7}, "payload": {"class": "TypeError", "message": "mine", "context": {"log": "order 17 failed"}}}));
        let out = glint_home(&url, &home, &[], &["hook"], &bash);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let text = v["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(text.contains("TypeError: mine, logged as \"order 17 failed\" at ") && text.contains("app.js:7") && !text.contains("another agent"), "{text}");
        let out = glint_home(&url, &home, &[], &["hook"], &stop);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let reason = v["reason"].as_str().unwrap();
        assert!(reason.contains("recorded 1 failure") && reason.contains("mine") && !reason.contains("another agent"), "{reason}");
    })
    .await;
    let _ = std::fs::remove_dir_all(sandbox_home("worktrees"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clean_command_after_the_last_edit_clears_earlier_failures_for_the_stop_guard() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = sandbox_home("clean-rerun");
    let repo = home.join("src/billing");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |a: &[&str]| assert!(Command::new("git").args(a).current_dir(&repo).output().unwrap().status.success());
    git(&["init", "-q"]);
    std::fs::write(repo.join("run.py"), "print(1)").unwrap();
    git(&["add", "-A"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "x"]);
    let repo_s = repo.display().to_string();
    blocking(move || {
        let cwd = serde_json::to_string(&repo_s).unwrap();
        let start = format!(r#"{{"hook_event_name":"SessionStart","session_id":"c1","cwd":{cwd}}}"#);
        let bash = format!(r#"{{"hook_event_name":"PostToolUse","session_id":"c1","cwd":{cwd},"tool_name":"Bash","tool_input":{{"command":"python3 run.py"}}}}"#);
        let stop = format!(r#"{{"hook_event_name":"Stop","session_id":"c1","cwd":{cwd}}}"#);
        post(addr, serde_json::json!({"kind": "core.log", "project": "billing", "payload": {"message": "before"}}));
        glint_home(&url, &home, &[], &["hook"], &start);
        // The job fails (the error is in a file the fix never touches)...
        post(addr, serde_json::json!({"kind": "core.exception", "project": "billing", "origin": {"file": format!("{repo_s}/fees.py")}, "payload": {"class": "KeyError", "message": "eur"}}));
        assert!(!glint_home(&url, &home, &[], &["hook"], &bash).stdout.is_empty());
        // ...the agent edits the caller, then reruns: nothing fails, nothing is recorded, and the
        // hook says the failure did not come back.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(repo.join("run.py"), "print(2)").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let fixed = String::from_utf8_lossy(&glint_home(&url, &home, &[], &["hook"], &bash).stdout).into_owned();
        assert!(fixed.contains("did not happen again") && fixed.contains("KeyError"), "{fixed}");
        let out = glint_home(&url, &home, &[], &["hook"], &stop);
        assert!(out.stdout.is_empty(), "fixed and rerun clean: {}", String::from_utf8_lossy(&out.stdout));
    })
    .await;
    let _ = std::fs::remove_dir_all(sandbox_home("clean-rerun"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failure_report_names_the_callers_and_a_new_session_names_the_failure() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = sandbox_home("code-lines");
    let repo = home.join("src/shopgraph");
    for (p, t) in [
        ("billing/fees.py", "RATES = {'EUR': 1}\n\ndef fee_for(amount, currency):\n    return amount * RATES[currency]\n"),
        ("billing/ledger.py", "from billing.fees import fee_for\n\ndef post(row):\n    return fee_for(row['amount'], row['cur'].lower())\n"),
    ] {
        std::fs::create_dir_all(repo.join(p).parent().unwrap()).unwrap();
        std::fs::write(repo.join(p), t).unwrap();
    }
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let (fees, ledger) = (repo.join("billing/fees.py").display().to_string(), repo.join("billing/ledger.py").display().to_string());
    let (fees2, ledger2, repo_s) = (fees.clone(), ledger.clone(), repo.display().to_string());
    let cwd = serde_json::to_string(&repo.display().to_string()).unwrap();
    blocking(move || {
        let start = format!(r#"{{"hook_event_name":"SessionStart","session_id":"g1","cwd":{cwd}}}"#);
        let bash = format!(r#"{{"hook_event_name":"PostToolUse","session_id":"g1","cwd":{cwd},"tool_name":"Bash","tool_input":{{"command":"python3 run.py"}}}}"#);
        let failure = serde_json::json!({"kind": "core.exception", "project": "shopgraph", "payload": {"class": "KeyError", "message": "'eur'", "frames": [
            {"file": fees, "line": 4, "fn": "fee_for", "vars": {"amount": "1250", "currency": "'eur'"}},
            {"file": ledger, "line": 4, "fn": "post", "vars": {"row": "{'amount': 1250, 'cur': 'EUR'}"}}]}});
        post(addr, serde_json::json!({"kind": "core.log", "project": "shopgraph", "payload": {"message": "before"}}));
        // Nothing failed yet: SessionStart adds nothing.
        assert!(glint_home(&url, &home, &[], &["hook"], &start).stdout.is_empty());
        post(addr, failure.clone());
        // glintd indexes the checkout as the failure arrives (a debug build takes about a second
        // for its first index, more on a busy CI runner; the hook waits 300 ms and says nothing
        // about code until then). Each request waits at most 2 s, so ask until it is ready.
        let newest: Value = ureq::get(&format!("{url}/v1/events?limit=1")).set("x-glint", "1").call().unwrap().into_json().unwrap();
        let id = newest["events"][0]["id"].as_str().unwrap().to_owned();
        let indexing = std::time::Instant::now();
        loop {
            let ready: Value = ureq::get(&format!("{url}/v1/graph/failure?id={id}&wait_ms=2000")).set("x-glint", "1").call().unwrap().into_json().unwrap();
            if ready["pending"] == false {
                break;
            }
            assert!(indexing.elapsed() < std::time::Duration::from_secs(30), "the checkout was not indexed within 30 s: {ready}");
        }
        let t0 = std::time::Instant::now();
        let out = glint_home(&url, &home, &[], &["hook"], &bash);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let text = v["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_owned();
        assert!(text.contains("KeyError: 'eur'"), "{text}");
        assert!(text.contains("KeyError: 'eur' at billing/fees.py:4 ("), "paths relative to the checkout: {text}");
        assert!(text.contains("\n  at fees.py:4  amount=1250  currency='eur'  ← post(row={'amount': 1250, 'cur': 'EUR'})\n"), "{text}");
        assert!(text.contains("\n  `currency` came in as a parameter: billing/ledger.py:4 passes `row['cur'].lower()`\n"), "{text}");
        assert!(!text.contains("is called from"), "the callers stay in glint_last_error: {text}");
        assert!(t0.elapsed() < std::time::Duration::from_secs(2), "the report never waits long for the index");
        assert!(text.len() <= 420, "short: {} bytes\n{text}", text.len());
        // A new session in this checkout: one line naming the failure, nothing else.
        let out = glint_home(&url, &home, &[], &["hook"], &start.replace("g1", "g2"));
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let text = v["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(text.starts_with("Glint saw 1 failure in shopgraph in the last 24 h; newest KeyError: 'eur' at billing/fees.py:4 ("), "{text}");
        assert_eq!(text.lines().count(), 1, "{text}");
        // Opening a file that failed: one line, once per session; other files: nothing.
        let read = |f: &str, session: &str| {
            let body = serde_json::json!({"hook_event_name": "PostToolUse", "session_id": session, "cwd": repo_s, "tool_name": "Read", "tool_input": {"file_path": f}});
            let t = std::time::Instant::now();
            let out = glint_home(&url, &home, &[], &["hook"], &body.to_string());
            (t.elapsed(), String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let (took, out) = read(&fees2, "g2");
        let v: Value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}"));
        let text = v["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(text.starts_with("Glint: this file failed once in the last 7 days, last KeyError: 'eur' at line 4 ("), "{text}");
        assert!(text.ends_with("min ago)  amount=1250  currency='eur'."), "{text}");
        assert!(took < std::time::Duration::from_millis(500), "{took:?}");
        assert!(read(&fees2, "g2").1.is_empty(), "once per file per session");
        assert!(read(&ledger2, "g2").1.contains("at line 4"), "a file on the stack counts too");
        assert!(read(&repo_s.replace("shopgraph", "shopgraph/run.py"), "g2").1.is_empty(), "a file that never failed: nothing");
        // Agent context off: silent even with failures.
        assert!(glint_home(&url, &home, &[("GLINT_AGENT_CONTEXT", "0")], &["hook"], &start.replace("g1", "g3")).stdout.is_empty());
    })
    .await;
    let _ = std::fs::remove_dir_all(sandbox_home("code-lines"));
}

/// One failure in project `shop` while each agent's shell command ran: every agent hears it in
/// its own format, at the moment, and its turn's end is held once.
#[tokio::test(flavor = "multi_thread")]
async fn codex_gemini_and_cursor_hear_failures_in_their_own_format() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = sandbox_home("agents");
    blocking(move || {
        let run = |agent: &str, body: Value| -> Option<Value> {
            let out = glint_home(&url, &home, &[], &["hook", "--agent", agent], &body.to_string());
            assert!(out.status.success());
            (!out.stdout.is_empty()).then(|| serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{agent}: {}", String::from_utf8_lossy(&out.stdout))))
        };
        let fail = |msg: &str| post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "run": format!("r-{msg}"), "payload": {"class": "KeyError", "message": msg}}));
        post(addr, serde_json::json!({"kind": "core.log", "project": "shop", "payload": {"message": "before"}}));

        // Codex: Claude Code's shapes both ways; Bash output is a plain string.
        assert!(run("codex", serde_json::json!({"hook_event_name": "SessionStart", "session_id": "cx1", "cwd": "/a/shop", "source": "startup"})).is_none(), "quiet: nothing failed");
        fail("codex-eur");
        let v = run("codex", serde_json::json!({"hook_event_name": "PostToolUse", "session_id": "cx1", "cwd": "/a/shop", "turn_id": "t1", "tool_name": "Bash", "tool_use_id": "c1", "tool_input": {"command": "python app.py"}, "tool_response": "Traceback (most recent call last):\nKeyError: 'codex-eur'"})).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert!(v["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains("KeyError: codex-eur"), "{v}");
        let v = run("codex", serde_json::json!({"hook_event_name": "Stop", "session_id": "cx1", "cwd": "/a/shop", "stop_hook_active": false})).unwrap();
        assert_eq!(v["decision"], "block");
        assert!(run("codex", serde_json::json!({"hook_event_name": "Stop", "session_id": "cx1", "cwd": "/a/shop", "stop_hook_active": true})).is_none(), "never twice");

        // Gemini CLI: AfterTool context, AfterAgent denies once.
        run("gemini", serde_json::json!({"hook_event_name": "SessionStart", "session_id": "gm1", "cwd": "/a/shop", "source": "startup"}));
        fail("gemini-gbp");
        let v = run("gemini", serde_json::json!({"hook_event_name": "AfterTool", "session_id": "gm1", "cwd": "/a/shop", "tool_name": "run_shell_command", "tool_input": {"command": "python app.py"}, "tool_response": {"llmContent": "Output: (empty)\nExit Code: 1", "returnDisplay": ""}})).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "AfterTool");
        assert!(v["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains("KeyError: gemini-gbp"), "{v}");
        let v = run("gemini", serde_json::json!({"hook_event_name": "AfterAgent", "session_id": "gm1", "cwd": "/a/shop", "prompt": "fix", "prompt_response": "done", "stop_hook_active": false})).unwrap();
        assert_eq!(v["decision"], "deny");
        assert!(v["reason"].as_str().unwrap().starts_with("Before you finish"));

        // Cursor: flat fields; the conversation id is the session; the stop becomes a follow-up.
        let base = serde_json::json!({"conversation_id": "cu1", "generation_id": "g1", "cursor_version": "3.2.1", "workspace_roots": ["/a/shop"]});
        let with = |extra: Value| {
            let mut v = base.clone();
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            v
        };
        run("cursor", with(serde_json::json!({"hook_event_name": "sessionStart", "session_id": "cu1"})));
        fail("cursor-chf");
        let v = run("cursor", with(serde_json::json!({"hook_event_name": "postToolUse", "tool_name": "Shell", "tool_use_id": "t1", "cwd": "/a/shop", "tool_input": {"command": "python app.py"}, "tool_output": "{\"exitCode\":1,\"stdout\":\"\"}"}))).unwrap();
        assert!(v["additional_context"].as_str().unwrap().contains("KeyError: cursor-chf"), "{v}");
        let v = run("cursor", with(serde_json::json!({"hook_event_name": "stop", "status": "completed", "loop_count": 0}))).unwrap();
        assert!(v["followup_message"].as_str().unwrap().starts_with("Before you finish"), "{v}");

        // Each agent's hooks are its own run in Glint, and its own name in the Agents view.
        for (run_id, framework) in [("codex:cx1", "codex"), ("gemini-cli:gm1", "gemini-cli"), ("cursor:cu1", "cursor")] {
            let got = events(addr, &format!("run={run_id}"));
            assert!(!got.is_empty() && got.iter().all(|e| e["origin"]["framework"] == framework), "{run_id}");
        }
        let stats: Value = ureq::get(&format!("{url}/v1/agents/stats")).set("X-Glint", "1").call().unwrap().into_json().unwrap();
        let s = stats.to_string();
        assert!(s.contains("\"codex\"") && s.contains("\"gemini-cli\"") && s.contains("\"cursor\""), "{s}");
    })
    .await;
    let _ = std::fs::remove_dir_all(sandbox_home("agents"));
}

/// Cursor runs Claude Code's hooks too. With Glint's Cursor hook installed, the Claude Code
/// one stays out of the way; without it, it speaks Cursor's format.
#[tokio::test(flavor = "multi_thread")]
async fn a_cursor_payload_through_claude_codes_hook_is_handled_once() {
    let addr = start().await;
    let url = format!("http://{addr}");
    let home = sandbox_home("cursor-claude");
    blocking(move || {
        let start = serde_json::json!({"hook_event_name": "sessionStart", "conversation_id": "cc1", "generation_id": "g", "cursor_version": "3.2.1", "workspace_roots": ["/a/shop"], "session_id": "cc1"});
        let stop = serde_json::json!({"hook_event_name": "stop", "conversation_id": "cc1", "generation_id": "g", "cursor_version": "3.2.1", "workspace_roots": ["/a/shop"], "loop_count": 0});
        post(addr, serde_json::json!({"kind": "core.log", "project": "shop", "payload": {"message": "before"}}));
        glint_home(&url, &home, &[], &["hook"], &start.to_string());
        post(addr, serde_json::json!({"kind": "core.exception", "project": "shop", "run": "x", "payload": {"class": "E", "message": "in cursor"}}));
        std::fs::create_dir_all(home.join(".cursor")).unwrap();
        std::fs::write(home.join(".cursor/hooks.json"), r#"{"version":1,"hooks":{"stop":[{"command":"/h/.glint/bin/glint hook --agent cursor"}]}}"#).unwrap();
        assert!(glint_home(&url, &home, &[], &["hook"], &stop.to_string()).stdout.is_empty(), "Glint's Cursor hook handles it");
        std::fs::remove_file(home.join(".cursor/hooks.json")).unwrap();
        let out = glint_home(&url, &home, &[], &["hook"], &stop.to_string());
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(v["followup_message"].as_str().unwrap().contains("in cursor"), "{v}");
        assert_eq!(events(addr, "run=cursor:cc1")[0]["origin"]["framework"], "cursor");
    })
    .await;
    let _ = std::fs::remove_dir_all(sandbox_home("cursor-claude"));
}

/// A glintd that accepts and never answers (busy, stuck): the hook gives up on time, well inside
/// the agents' 5 s, and a Read costs the agent well under a second.
#[test]
fn a_stuck_glintd_never_makes_the_hook_miss_its_timeout() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for s in listener.incoming().flatten() {
            held.push(s); // keep it open, say nothing
        }
    });
    let home = sandbox_home("stuck");
    let repo = home.join("app");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let cwd = serde_json::to_string(&repo.display().to_string()).unwrap();
    for (tool, limit) in [("Bash", 5.0), ("Read", 2.0)] {
        let event = format!(r#"{{"hook_event_name":"PostToolUse","session_id":"s1","cwd":{cwd},"tool_name":"{tool}","tool_input":{{"command":"make","file_path":"a.py"}}}}"#);
        let t0 = std::time::Instant::now();
        let out = glint_home(&url, &home, &[], &["hook"], &event);
        let took = t0.elapsed().as_secs_f64();
        assert!(out.status.success(), "{out:?}");
        assert!(took < limit, "{tool}: the hook took {took:.1} s");
    }
    let _ = std::fs::remove_dir_all(home);
}
