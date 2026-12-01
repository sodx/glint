//! Every first-party SDK must pass the conformance suite. An SDK is skipped (with a note) when
//! its runtime is not installed, so `cargo test` works on any machine; CI installs them all.

use std::path::Path;
use std::process::Command;

fn conformance(runtime: &str, program: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join(program).exists() {
        eprintln!("skipping {program}: not present");
        return;
    }
    if Command::new(runtime).arg("--version").output().is_err() {
        eprintln!("skipping {program}: `{runtime}` not installed");
        return;
    }
    let out = Command::new(env!("CARGO_BIN_EXE_glint"))
        .current_dir(&root)
        .args(["conformance", "--", runtime, program])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{program} failed conformance:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn js_sdk_conforms() {
    conformance("node", "sdks/js/conformance.mjs");
}

#[test]
fn python_sdk_conforms() {
    conformance("python3", "sdks/python/conformance.py");
}

#[test]
fn php_sdk_conforms() {
    conformance("php", "sdks/php/conformance.php");
}

fn has(runtime: &str) -> bool {
    Command::new(runtime).arg("--version").output().is_ok_and(|o| o.status.success())
}

/// A glintd that is up but stalled: it accepts connections and never answers.
fn stalled_glintd() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for s in listener.incoming().flatten() {
            held.push(s);
        }
    });
    url
}

fn timed(cmd: &mut Command) -> std::time::Duration {
    let t = std::time::Instant::now();
    let out = cmd.env_remove("NODE_OPTIONS").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    t.elapsed()
}

#[test]
fn a_stalled_glintd_does_not_hold_up_a_node_program() {
    if !has("node") {
        return eprintln!("skipping: node not installed");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sdk = root.join("sdks/js/src/index.js").canonicalize().unwrap();
    let script = format!("const {{ default: glint }} = await import({:?}); glint(1); glint.log('x');", format!("file://{}", sdk.display()));
    let took = timed(Command::new("node").args(["--input-type=module", "-e", &script]).env("GLINT_URL", stalled_glintd()));
    // It was over 2 s (the whole request timeout) before.
    assert!(took < std::time::Duration::from_millis(1200), "node took {took:?} to exit");
}

#[test]
fn a_stalled_glintd_costs_php_one_short_wait_shared_by_later_processes() {
    if !has("php") {
        return eprintln!("skipping: php not installed");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let src = root.join("sdks/php/src").canonicalize().unwrap();
    let script = format!(
        "spl_autoload_register(function ($c) {{ require {0:?} . '/' . substr($c, 6) . '.php'; }}); require {0:?} . '/helpers.php'; glint(1); glint(2);",
        src.display().to_string()
    );
    let url = stalled_glintd();
    let first = timed(Command::new("php").args(["-n", "-r", &script]).env("GLINT_URL", &url));
    assert!(first < std::time::Duration::from_millis(1500), "first php took {first:?}");
    // The next process (php-fpm's next request) knows from the marker file and does not wait.
    let second = timed(Command::new("php").args(["-n", "-r", &script]).env("GLINT_URL", &url));
    assert!(second < std::time::Duration::from_millis(400), "second php took {second:?}");
}

#[test]
fn wordpress_reports_only_on_development_sites() {
    if !has("php") {
        return eprintln!("skipping: php not installed");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for mode in ["prod", "debug", "local"] {
        let out = Command::new("php").arg("-n").arg(root.join("sdks/php/tests/wordpress_env.php")).arg(mode).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok", "{mode}: {}", String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn symfony_hooks_in_only_where_it_should() {
    if !has("php") {
        return eprintln!("skipping: php not installed");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for mode in ["preload", "dev", "trace", "prod", "broken"] {
        let out = Command::new("php").arg("-n").arg(root.join("sdks/php/tests/symfony_kernel.php")).arg(mode).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok", "{mode}: {}", String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn laravel_sends_phases_and_components() {
    if !has("php") {
        return eprintln!("skipping: php not installed");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for mode in ["web", "worker", "prod", "broken"] {
        let out = Command::new("php").arg("-n").arg(root.join("sdks/php/tests/laravel_app.php")).arg(mode).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok", "{mode}: {}", String::from_utf8_lossy(&out.stderr));
    }
}

/// A glintd stand-in that answers every POST with `{}` and keeps the bodies.
fn collector() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let got = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let keep = got.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let keep = keep.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut len = 0;
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut body = vec![0; len];
                let _ = r.read_exact(&mut body);
                keep.lock().unwrap().push(String::from_utf8_lossy(&body).into_owned());
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}");
            });
        }
    });
    (url, got)
}

/// The global shim as `glint install` lays it out: global.mjs next to the SDK's src/.
fn global_shim(test: &str) -> std::path::PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("glint-global-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::copy(root.join("sdks/global/global.mjs"), dir.join("global.mjs")).unwrap();
    for f in std::fs::read_dir(root.join("sdks/js/src")).unwrap().flatten().filter(|f| f.path().is_file()) {
        std::fs::copy(f.path(), dir.join("src").join(f.file_name())).unwrap();
    }
    dir
}

#[cfg(unix)]
#[test]
fn a_node_process_stopped_by_a_signal_sends_what_it_had_and_still_dies_by_it() {
    use std::os::unix::process::ExitStatusExt;
    if !has("node") {
        eprintln!("skipping: node not installed");
        return;
    }
    let (url, got) = collector();
    let shim = global_shim("signal");
    let import = format!("file://{}", shim.join("global.mjs").display());
    let run = |code: &str| {
        Command::new("node")
            .args(["--import", &import, "--input-type=module", "-e", code])
            .env("GLINT_URL", &url)
            .env("NODE_OPTIONS", "")
            .env_remove("GLINT_ENABLED")
            .output()
            .unwrap()
    };
    // No handler of its own: the event arrives and the process still ends by SIGTERM.
    let out = run(r#"glint("before the signal"); process.kill(process.pid, "SIGTERM"); setInterval(() => {}, 1000);"#);
    assert_eq!(out.status.signal(), Some(15), "{out:?}");
    assert!(got.lock().unwrap().iter().any(|b| b.contains("before the signal")), "{:?}", got.lock().unwrap());
    // A handler of its own: it runs, decides how to exit, and the event still arrives.
    let out = run(r#"process.on("SIGTERM", () => { console.log("graceful"); process.exit(3); }); glint("with a handler"); process.kill(process.pid, "SIGTERM"); setInterval(() => {}, 1000);"#);
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "graceful");
    assert!(got.lock().unwrap().iter().any(|b| b.contains("with a handler")));
    let _ = std::fs::remove_dir_all(shim);
}

/// The shim stays out of the way: a process that has sent nothing keeps Node's own signal
/// behaviour (no listeners), and tools such as tsc or npm load none of Glint.
#[test]
fn the_node_shim_adds_nothing_to_processes_that_do_not_use_it() {
    if !has("node") {
        eprintln!("skipping: node not installed");
        return;
    }
    let (url, _got) = collector();
    let shim = global_shim("quiet");
    let import = format!("file://{}", shim.join("global.mjs").display());
    let probe = r#"console.log(typeof globalThis.glint, process.listenerCount("SIGINT")); if (typeof glint === "function") { glint(1); console.log(process.listenerCount("SIGINT")); }"#;
    let tool = shim.join("tsc.js");
    std::fs::write(&tool, probe).unwrap();
    let app = shim.join("server.js");
    std::fs::write(&app, probe).unwrap();
    let run = |script: &std::path::Path| {
        let out = Command::new("node").args(["--import", &import, script.to_str().unwrap()]).env("GLINT_URL", &url).env("NODE_OPTIONS", "").env_remove("GLINT_ENABLED").output().unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).split_whitespace().map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(run(&tool), ["undefined", "0"], "tsc gets nothing");
    assert_eq!(run(&app), ["function", "0", "1"], "signal handler only after the first event");
    let _ = std::fs::remove_dir_all(shim);
}

/// An uncaught error is placed where the program threw, not in the shim that reports it: two
/// different crashes of one class must stay two problems.
#[test]
fn a_node_uncaught_error_points_at_the_line_that_threw() {
    if !has("node") {
        eprintln!("skipping: node not installed");
        return;
    }
    let (url, got) = collector();
    let shim = global_shim("uncaught");
    let import = format!("file://{}", shim.join("global.mjs").display());
    let app = shim.join("app.mjs");
    std::fs::write(&app, "function total(order) {\n  return order.lines.length;\n}\ntotal({ id: 7 });\n").unwrap();
    let out = Command::new("node")
        .args(["--import", &import, app.to_str().unwrap()])
        .env("GLINT_URL", &url)
        .env("NODE_OPTIONS", "")
        .env_remove("GLINT_ENABLED")
        .output()
        .unwrap();
    assert!(!out.status.success(), "{out:?}");
    let all = events(&got);
    let exc = all.iter().find(|e| e["kind"] == "core.exception").unwrap_or_else(|| panic!("{all:?}"));
    assert_eq!(exc["meta"]["label"], "uncaught", "{exc}");
    assert!(exc["origin"]["file"].as_str().unwrap().ends_with("app.mjs"), "{exc}");
    assert_eq!(exc["origin"]["line"], 2, "{exc}");
    assert_eq!(exc["origin"]["fn"], "total", "{exc}");
    let _ = std::fs::remove_dir_all(shim);
}

/// A wrapper around fetch that only passes its arguments on (a request ledger) is not where a
/// request comes from: the caller is, with the frames below it kept in origin.stack. Functions
/// named in GLINT_ORIGIN_SKIP are skipped too.
#[test]
fn a_node_request_through_a_forwarding_wrapper_points_at_its_caller() {
    if !has("node") {
        eprintln!("skipping: node not installed");
        return;
    }
    let (url, got) = collector();
    let shim = global_shim("wrapper");
    let import = format!("file://{}", shim.join("global.mjs").display());
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::write(shim.join("ledger.mjs"), "const real = globalThis.fetch;\nfunction note(a) { globalThis.seen = a[0]; }\nglobalThis.fetch = function ledgered(...args) { note(args); return real.apply(this, args); };\n").unwrap();
    std::fs::write(shim.join("retry.mjs"), "export function withRetry(url) {\n  const u = url;\n  return fetch(u);\n}\n").unwrap();
    std::fs::write(
        shim.join("app.mjs"),
        format!("import \"./ledger.mjs\";\nimport {{ withRetry }} from \"./retry.mjs\";\nasync function loadOrders() {{\n  await fetch(\"http://127.0.0.1:{closed}/orders\").catch(() => {{}});\n}}\nawait loadOrders();\nawait withRetry(\"http://127.0.0.1:{closed}/retry\").catch(() => {{}});\n"),
    )
    .unwrap();
    let out = Command::new("node")
        .args(["--import", &import, shim.join("app.mjs").to_str().unwrap()])
        .env("GLINT_URL", &url)
        .env("GLINT_ORIGIN_SKIP", "withRetry")
        .env("NODE_OPTIONS", "")
        .env_remove("GLINT_ENABLED")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let all = events(&got);
    let req = |path: &str| all.iter().find(|e| e["kind"] == "http.request" && e["payload"]["url"].as_str().is_some_and(|u| u.ends_with(path))).unwrap_or_else(|| panic!("{all:?}")).clone();
    let orders = req("/orders");
    assert!(orders["origin"]["file"].as_str().unwrap().ends_with("app.mjs"), "{orders}");
    assert_eq!(orders["origin"]["line"], 4, "{orders}");
    assert_eq!(orders["origin"]["stack"][0]["line"], 6, "{orders}");
    let retry = req("/retry");
    assert!(retry["origin"]["file"].as_str().unwrap().ends_with("app.mjs"), "{retry}");
    assert_eq!(retry["origin"]["line"], 7, "{retry}");
    let _ = std::fs::remove_dir_all(shim);
}

/// Every event the collector got, from JSON arrays, objects and NDJSON alike.
fn events(got: &std::sync::Mutex<Vec<String>>) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    for body in got.lock().unwrap().iter() {
        for chunk in body.lines() {
            match serde_json::from_str::<serde_json::Value>(chunk) {
                Ok(serde_json::Value::Array(a)) => out.extend(a),
                Ok(v) => out.push(v),
                Err(_) => {}
            }
        }
    }
    out
}

#[test]
fn a_node_fetch_refused_on_this_machine_is_a_warning_not_a_failure() {
    if !has("node") {
        eprintln!("skipping: node not installed");
        return;
    }
    let (url, got) = collector();
    let shim = global_shim("refused");
    let import = format!("file://{}", shim.join("global.mjs").display());
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let code = format!(r#"for (let i = 0; i < 2; i++) await fetch("http://127.0.0.1:{closed}/health").catch(() => {{}}); glint("polled");"#);
    let out = Command::new("node")
        .args(["--import", &import, "--input-type=module", "-e", &code])
        .env("GLINT_URL", &url)
        .env("NODE_OPTIONS", "")
        .env_remove("GLINT_ENABLED")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let all = events(&got);
    let polls: Vec<_> = all.iter().filter(|e| e["kind"] == "http.request").collect();
    assert_eq!(polls.len(), 2, "{all:?}");
    for p in polls {
        assert_eq!(p["meta"]["level"], "warn", "{p}");
        assert_eq!(p["payload"]["refused"], true, "{p}");
    }
    let _ = std::fs::remove_dir_all(shim);
}

/// The Python shim as `glint install` lays it out, pointing at this checkout's SDK.
fn python_shim() -> std::path::PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("glint-pyshim-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sdk = std::fs::canonicalize(root.join("sdks/python")).unwrap();
    let shim = std::fs::read_to_string(root.join("sdks/global/glint_builtin.py")).unwrap().replace("__GLINT_SDK__", &sdk.display().to_string());
    std::fs::write(dir.join("glint_builtin.py"), shim).unwrap();
    dir
}

#[test]
fn a_python_job_that_catches_and_logs_an_error_reports_it() {
    if !has("python3") {
        eprintln!("skipping: python3 not installed");
        return;
    }
    let (url, got) = collector();
    let shim = python_shim();
    // As the .pth does: the shim first, then the program. No framework anywhere.
    let code = r#"
import glint_builtin
import logging, sys
log = logging.getLogger("billing")
log.warning("only a warning")
assert "glint" not in sys.modules, "a warning imports nothing"
def fee(cur):
    return {"EUR": 1}[cur]
for cur in ["EUR", "eur"]:
    try:
        fee(cur)
    except Exception:
        log.exception("invoice %s failed", cur)
log.error("plain error line")
print("job done")
"#;
    let out = Command::new("python3")
        .args(["-c", code])
        .env("PYTHONPATH", &shim)
        .env("GLINT_URL", &url)
        .env_remove("GLINT_ENABLED")
        .env_remove("GLINT_FRAMEWORKS")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "job done");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("invoice eur failed") && stderr.contains("KeyError"), "logging still prints as before: {stderr}");
    let all = events(&got);
    let exc: Vec<_> = all.iter().filter(|e| e["kind"] == "core.exception").collect();
    assert_eq!(exc.len(), 1, "{all:?}");
    assert_eq!(exc[0]["payload"]["class"], "KeyError");
    assert_eq!(exc[0]["meta"]["label"], "logged");
    assert_eq!(exc[0]["payload"]["context"]["log"], "invoice eur failed", "{}", exc[0]);
    assert_eq!(exc[0]["payload"]["frames"][0]["vars"]["cur"], "'eur'", "the failing frame's values: {}", exc[0]);
    assert!(all.iter().any(|e| e["kind"] == "core.log" && e["payload"]["message"] == "plain error line" && e["meta"]["level"] == "error"), "{all:?}");
    assert!(!all.iter().any(|e| e["payload"]["message"] == "only a warning"), "below ERROR stays out: {all:?}");
    let _ = std::fs::remove_dir_all(shim);
}

#[test]
fn a_node_crash_carries_the_failing_frames_values() {
    if !has("node") {
        eprintln!("skipping: node not installed");
        return;
    }
    let (url, got) = collector();
    let shim = global_shim("locals");
    let import = format!("file://{}", shim.join("global.mjs").display());
    let dir = std::env::temp_dir().join(format!("glint-locals-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.mjs"),
        "const ZONES = { EU: { base: 5 } };\nfunction shippingFor(zone, kg) { const extra = kg * 2; return zone.base + extra; }\nfunction quote(order, apiToken) { return shippingFor(ZONES[order.country], order.kg); }\nfor (let i = 0; i < 50; i++) { try { JSON.parse('{'); } catch {} }\nquote({ country: 'NZ', kg: 3 }, 'sk-123');\n",
    )
    .unwrap();
    let out = Command::new("node").args(["--import", &import, "app.mjs"]).current_dir(&dir).env("GLINT_URL", &url).env("NODE_OPTIONS", "").env_remove("GLINT_ENABLED").output().unwrap();
    assert!(!out.status.success(), "it still crashes: {out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("TypeError"), "{out:?}");
    let all = events(&got);
    let exc = all.iter().find(|e| e["kind"] == "core.exception").unwrap_or_else(|| panic!("{all:?}"));
    let frames = exc["payload"]["frames"].as_array().unwrap();
    assert_eq!(frames[0]["vars"]["zone"], "undefined", "{exc}");
    assert_eq!(frames[0]["vars"]["kg"], "3", "{exc}");
    assert_eq!(frames[1]["vars"]["apiToken"], "[redacted]", "{exc}");
    assert!(frames[1]["vars"]["order"].as_str().unwrap().contains("country: \"NZ\""), "{exc}");
    let size: usize = frames.iter().filter_map(|f| f["vars"].as_object()).flat_map(|m| m.iter()).map(|(k, v)| k.len() + v.as_str().unwrap().len() + 2).sum();
    assert!(size <= 300, "{size}");
    let _ = std::fs::remove_dir_all(shim);
    let _ = std::fs::remove_dir_all(dir);
}

/// A native addon's object as a local (better-sqlite3, sharp, bcrypt): to preview it V8 calls its
/// native getters while the program is paused in a throw, and one that throws there aborts the
/// process from C++. A getter with no script behind it is called the same way, so here it is
/// `process.abort` itself: the values are read without calling it, and the program dies of its own
/// TypeError, not of Glint.
#[test]
fn a_native_object_among_the_locals_never_kills_the_program() {
    if !has("node") {
        eprintln!("skipping: node not installed");
        return;
    }
    let (url, got) = collector();
    let shim = global_shim("native-locals");
    let import = format!("file://{}", shim.join("global.mjs").display());
    let dir = std::env::temp_dir().join(format!("glint-native-locals-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.mjs"),
        "class Connection {}\nObject.defineProperty(Connection.prototype, 'busy', { get: process.abort.bind(process) });\nfunction save(order, conn) { const byId = new Map([[order.id, conn]]); const seen = new Set([conn]); const all = [conn]; const at = { conn }; return conn.query(order.id); }\nsave({ id: 7, total: 12.5 }, new Connection());\n",
    )
    .unwrap();
    let out = Command::new("node").args(["--import", &import, "app.mjs"]).current_dir(&dir).env("GLINT_URL", &url).env("NODE_OPTIONS", "").env_remove("GLINT_ENABLED").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "it dies of its own error, not an abort: {out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("conn.query is not a function"), "{out:?}");
    let all = events(&got);
    let exc = all.iter().find(|e| e["kind"] == "core.exception").unwrap_or_else(|| panic!("{all:?}"));
    let vars = &exc["payload"]["frames"][0]["vars"];
    assert_eq!(vars["conn"], "Connection", "{exc}");
    assert!(vars["order"].as_str().unwrap().contains("id: 7"), "{exc}");
    assert_eq!(vars["all"], "[Connection]", "{exc}");
    assert_eq!(vars["at"], "{conn: Connection}", "{exc}");
    let _ = std::fs::remove_dir_all(shim);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_php_crash_carries_the_failing_calls_arguments() {
    if !has("php") {
        eprintln!("skipping: php not installed");
        return;
    }
    let (url, got) = collector();
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    let dir = std::env::temp_dir().join(format!("glint-phpargs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::copy(root.join("sdks/global/autoload.php"), dir.join("autoload.php")).unwrap();
    for f in std::fs::read_dir(root.join("sdks/php/src")).unwrap().flatten() {
        std::fs::copy(f.path(), dir.join("src").join(f.file_name())).unwrap();
    }
    std::fs::write(
        dir.join("app.php"),
        "<?php\nfunction rate(string $currency, int $amount) { $r = ['EUR' => 1]; return $amount * $r[$currency] ?? throw new RuntimeException(\"no rate {$currency}\"); }\nfunction post(array $row, string $password) { return rate(strtolower($row['cur']), $row['amount']); }\nfunction fail(string $currency) { throw new RuntimeException(\"no rate {$currency}\"); }\nfunction entry(array $row, string $password) { return fail(strtolower($row['cur'])); }\nentry(['cur' => 'GBP', 'amount' => 1250], 'hunter2');\n",
    )
    .unwrap();
    let out = Command::new("php")
        .args(["-d", "zend.exception_ignore_args=1", "-d", &format!("auto_prepend_file={}", dir.join("autoload.php").display()), "app.php"])
        .current_dir(&dir)
        .env("GLINT_URL", &url)
        .env_remove("GLINT_ENABLED")
        .env_remove("APP_ENV")
        .output()
        .unwrap();
    assert!(!out.status.success(), "{out:?}");
    let all = events(&got);
    let exc = all.iter().find(|e| e["kind"] == "core.exception").unwrap_or_else(|| panic!("{all:?} {out:?}"));
    let frames = exc["payload"]["frames"].as_array().unwrap();
    assert_eq!(frames[0]["vars"]["$currency"], "'gbp'", "{exc}");
    assert_eq!(frames[1]["vars"]["$row"], "['cur' => 'GBP', 'amount' => 1250]", "{exc}");
    assert_eq!(frames[1]["vars"]["$password"], "[redacted]", "{exc}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The React Native module, run in Node with React Native's globals, Metro's symbolicate and
/// glintd faked (`sdks/js/test/react-native.mjs`).
#[test]
fn react_native_module_reports_what_an_app_does() {
    if !has("node") {
        return eprintln!("skipping: node not installed");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("node").arg("sdks/js/test/react-native.mjs").current_dir(&root).env_remove("NODE_OPTIONS").output().unwrap();
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// PHPUnit keeps expected and actual only in the message for `assertSame` on numbers, Pest's
/// `toBe()` and Mockery counts: the PHP SDK reads them from there (`sdks/php/tests/compared.php`).
#[test]
fn php_test_failures_carry_expected_and_actual_from_the_message() {
    if !has("php") {
        return eprintln!("skipping: php not installed");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("php").args(["-n", "sdks/php/tests/compared.php"]).current_dir(&root).output().unwrap();
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// A W3C `traceparent` header (sent by the browser script with a page's own calls) gives the
/// server SDKs the trace id that links a request's run to its page (PROTOCOL.md §7.4).
#[test]
fn server_sdks_read_the_trace_of_a_traceparent() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut ran = 0;
    for (bin, args) in [("node", vec!["sdks/js/test/traceparent.mjs"]), ("php", vec!["-n", "sdks/php/tests/traceparent.php"]), ("python3", vec!["-s", "sdks/python/tests/test_traceparent.py"])] {
        if !has(bin) {
            eprintln!("skipping {bin}: not installed");
            continue;
        }
        let out = Command::new(bin).args(&args).current_dir(&root).env_remove("NODE_OPTIONS").env_remove("PYTHONPATH").output().unwrap();
        assert!(out.status.success(), "{bin}: {}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        ran += 1;
    }
    eprintln!("{ran} SDKs checked");
}

/// `glint-browser` (`sdks/browser/index.js`): silent without the browser script, forwarding with it,
/// never throwing into the page (`sdks/browser/test/wrapper.mjs`).
#[test]
fn browser_wrapper_is_safe_without_the_script() {
    if !has("node") {
        return eprintln!("skipping: node not installed");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("node").arg("sdks/browser/test/wrapper.mjs").current_dir(&root).env_remove("NODE_OPTIONS").output().unwrap();
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// Every SDK is off by default in production by the same rule (spec/conformance/README.md, rule
/// 7): `production`, `prod` or `live` in `APP_ENV`, `ENV` or `ENVIRONMENT`, any case, plus the
/// ecosystem's own variables; `GLINT_ENABLED` wins either way.
#[test]
fn every_sdk_is_off_in_production_by_the_same_rule() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let js = format!("import {{ enabled }} from 'file://{}'; console.log(enabled())", root.join("sdks/js/src/index.js").display());
    let py = format!("import sys; sys.path.insert(0, {:?}); import _config; print(str(_config._enabled_from_env()).lower())", root.join("sdks/python/glint").display().to_string());
    let php = format!(
        "require {:?}; $m = new ReflectionMethod('Glint\\\\Transport', 'enabledFromEnv'); $m->setAccessible(true); echo $m->invoke(null) ? 'true' : 'false';",
        root.join("sdks/php/src/Transport.php").display().to_string()
    );
    let sdks: [(&str, Vec<&str>, &str); 3] = [("node", vec!["--input-type=module", "-e"], js.as_str()), ("python3", vec!["-s", "-c"], py.as_str()), ("php", vec!["-n", "-r"], php.as_str())];
    let vars = ["GLINT_ENABLED", "APP_ENV", "ENV", "ENVIRONMENT", "NODE_ENV", "PYTHON_ENV", "DJANGO_ENV", "FLASK_ENV", "NODE_OPTIONS"];
    let cases: &[(&[(&str, &str)], bool)] = &[
        (&[], true),
        (&[("APP_ENV", "production")], false),
        (&[("APP_ENV", "prod")], false),
        (&[("ENV", " Live ")], false),
        (&[("ENVIRONMENT", "PRODUCTION")], false),
        (&[("APP_ENV", "staging")], true),
        (&[("APP_ENV", "prod"), ("GLINT_ENABLED", "1")], true),
        (&[("GLINT_ENABLED", "0")], false),
    ];
    for (runtime, args, code) in &sdks {
        if !has(runtime) {
            eprintln!("skipping {runtime}: not installed");
            continue;
        }
        for (env, want) in cases {
            let mut cmd = Command::new(runtime);
            cmd.args(args).arg(code);
            for v in vars {
                cmd.env_remove(v);
            }
            cmd.envs(env.iter().copied());
            let out = cmd.output().unwrap();
            let got = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            assert_eq!(got, want.to_string(), "{runtime} with {env:?}: {}", String::from_utf8_lossy(&out.stderr));
        }
    }
}

/// Events sent to another machine leave with secrets replaced in every SDK, numbers kept; to
/// loopback they leave as they are (glintd redacts before storing).
#[test]
fn every_sdk_scrubs_secrets_before_they_leave_this_machine() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let batch = r#"[{"kind":"core.http","payload":{"headers":{"Authorization":"Bearer abc","accept":"*/*"},"usage":{"input_tokens":12},"body":{"password":"hunter2","name":"Ann"}}}]"#;
    let js = format!(
        "import {{ scrubReplacer }} from 'file://{}'; console.log(JSON.stringify(JSON.parse({batch:?}), scrubReplacer))",
        root.join("sdks/js/src/index.js").display()
    );
    let py = format!(
        "import sys, json; sys.path.insert(0, {:?}); from glint import _transport as t; print(t._remote('http://host.docker.internal:23600'), t._remote('http://127.0.0.1:23600')); print(json.dumps(t._scrub(json.loads({batch:?})), separators=(',', ':')))",
        root.join("sdks/python").display().to_string()
    );
    let php = format!(
        "require {:?}; $r = new ReflectionClass('Glint\\\\Transport'); $s = $r->getMethod('scrub'); $s->setAccessible(true); echo json_encode($s->invoke(null, json_decode({batch:?}, true)), JSON_UNESCAPED_SLASHES);",
        root.join("sdks/php/src/Transport.php").display().to_string()
    );
    for (runtime, args, code) in [("node", ["--input-type=module", "-e"], js), ("python3", ["-s", "-c"], py), ("php", ["-n", "-r"], php)] {
        if !has(runtime) {
            eprintln!("skipping {runtime}: not installed");
            continue;
        }
        let out = Command::new(runtime).args(args).arg(&code).env("GLINT_ENABLED", "0").env("NODE_OPTIONS", "").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{runtime}: {}", String::from_utf8_lossy(&out.stderr));
        if runtime == "python3" {
            assert!(text.starts_with("True False"), "{runtime}: {text}");
        }
        for want in [r#""Authorization":"[redacted]""#, r#""password":"[redacted]""#, r#""input_tokens":12"#, r#""name":"Ann""#, r#""accept":"*/*""#] {
            assert!(text.contains(want), "{runtime}: {want} not in {text}");
        }
    }
}

/// What a release must change together: every SDK names this build's version, and every SDK
/// hides the same keys (spec/secret-keys.txt). A version bumped in one place only, or a secret
/// pattern edited in one SDK, fails here instead of shipping.
#[test]
fn every_sdk_has_this_version_and_the_same_secret_keys() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
    let v = env!("CARGO_PKG_VERSION");
    for (file, want) in [
        ("sdks/js/package.json", format!("\"version\": \"{v}\"")),
        ("sdks/browser/package.json", format!("\"version\": \"{v}\"")),
        ("sdks/js/src/index.js", format!("export const VERSION = \"{v}\"")),
        ("sdks/python/glint/__init__.py", format!("__version__ = \"{v}\"")),
        ("sdks/python/pyproject.toml", format!("version = \"{v}\"")),
        ("sdks/php/src/Transport.php", format!("glint-php/{v}")),
        ("sdks/python/glint/_origin.py", format!("glint-python/{v}")),
        ("sdks/js/src/react-native-core.js", format!("glint-react-native/{v}")),
        ("sdks/js/src/metro.cjs", format!("glint-metro/{v}")),
        ("sdks/browser/glint.js", format!("glint-browser/{v}")),
        ("app/Cargo.toml", format!("version = \"{v}\"")),
        ("app/tauri.conf.json", format!("\"version\": \"{v}\"")),
    ] {
        assert!(read(file).contains(&want), "{file} does not say {want}: run app/release.sh, which sets every one");
    }
    let keys = read("spec/secret-keys.txt").trim().to_owned();
    for file in ["sdks/js/src/index.js", "sdks/js/src/locals.js", "sdks/js/src/react-native-core.js", "sdks/python/glint/_values.py", "sdks/python/glint/_transport.py", "sdks/php/src/Glint.php", "sdks/php/src/Transport.php"] {
        assert!(read(file).contains(&keys), "{file} does not use the keys of spec/secret-keys.txt");
    }
}
