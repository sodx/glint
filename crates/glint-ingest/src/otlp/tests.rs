use prost::Message;
use serde_json::{Value, json};

use super::proto::{self, any_value};
use super::*;
use glint_protocol::Level;

fn kv(k: &str, v: Value) -> Value {
    let any = match v {
        Value::String(s) => json!({ "stringValue": s }),
        Value::Bool(b) => json!({ "boolValue": b }),
        Value::Number(n) if n.is_i64() => json!({ "intValue": n.to_string() }),
        Value::Number(n) => json!({ "doubleValue": n }),
        Value::Array(a) => json!({ "arrayValue": { "values": a.into_iter().map(|x| json!({ "stringValue": x })).collect::<Vec<_>>() } }),
        other => panic!("unsupported {other}"),
    };
    json!({ "key": k, "value": any })
}

fn traces_json(attrs: Vec<Value>, events: Value, status: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "resourceSpans": [{
            "resource": { "attributes": [
                kv("service.name", json!("checkout")),
                kv("telemetry.sdk.language", json!("python")),
                kv("telemetry.sdk.name", json!("opentelemetry")),
                kv("telemetry.sdk.version", json!("1.30.0"))
            ]},
            "scopeSpans": [{
                "scope": { "name": "opentelemetry.instrumentation.anthropic" },
                "spans": [{
                    "traceId": "5B8EFFF798038103D269B633813FC60C",
                    "spanId": "EEE19B7EC3C1B174",
                    "parentSpanId": "EEE19B7EC3C1B173",
                    "name": "chat claude",
                    "kind": 3,
                    "startTimeUnixNano": "1795770000000000000",
                    "endTimeUnixNano": "1795770001250000000",
                    "attributes": attrs,
                    "events": events,
                    "status": status
                }]
            }]
        }]
    }))
    .unwrap()
}

#[test]
fn current_semconv_chat_span_becomes_llm_call() {
    let body = traces_json(
        vec![
            kv("gen_ai.operation.name", json!("chat")),
            kv("gen_ai.provider.name", json!("anthropic")),
            kv("gen_ai.request.model", json!("claude-sonnet-5-5")),
            kv("gen_ai.request.max_tokens", json!(1024)),
            kv("gen_ai.request.temperature", json!(0.2)),
            kv("gen_ai.usage.input_tokens", json!(812)),
            kv("gen_ai.usage.output_tokens", json!(64)),
            kv("gen_ai.usage.cache_read.input_tokens", json!(700)),
            kv("gen_ai.response.finish_reasons", json!(["end_turn"])),
            kv("gen_ai.input.messages", json!(r#"[{"role":"user","parts":[{"type":"text","content":"What is 2+2?"}]}]"#)),
            kv("gen_ai.output.messages", json!(r#"[{"role":"assistant","parts":[{"type":"text","content":"4"}]}]"#)),
        ],
        json!([]),
        json!({}),
    );
    let out = decode_traces(&body, Some("application/json")).unwrap();
    assert_eq!(out.len(), 1);
    let e = &out[0];
    assert_eq!(e.kind, "llm.call");
    assert_eq!(e.id.as_deref(), Some("otel-eee19b7ec3c1b174"));
    assert_eq!(e.parent.as_deref(), Some("otel-eee19b7ec3c1b173"));
    assert_eq!(e.run.as_deref(), Some("otel-5b8efff798038103d269b633813fc60c"));
    assert_eq!(e.project.as_deref(), Some("checkout"));
    assert_eq!(e.origin.lang.as_deref(), Some("python"));
    assert_eq!(e.origin.sdk.as_deref(), Some("opentelemetry/1.30.0"));
    assert_eq!(e.meta.label.as_deref(), Some("claude-sonnet-5-5"));
    let p = &e.payload;
    assert_eq!(p["provider"], "anthropic");
    assert_eq!(p["usage"], json!({"input": 812, "output": 64, "cache_read": 700}));
    assert_eq!(p["latency_ms"], 1250.0);
    assert_eq!(p["stop_reason"], json!(["end_turn"]));
    assert_eq!(p["messages"][0]["parts"][0]["content"], "What is 2+2?");
    assert_eq!(p["output"][0]["parts"][0]["content"], "4");
    assert_eq!(p["params"], json!({"max_tokens": 1024, "temperature": 0.2}));
    assert_eq!(e.ts.unwrap().timestamp(), 1_795_770_000);
}

#[test]
fn openllmetry_indexed_prompts() {
    let body = traces_json(
        vec![
            kv("gen_ai.system", json!("openai")),
            kv("gen_ai.request.model", json!("gpt-5")),
            kv("gen_ai.prompt.0.role", json!("system")),
            kv("gen_ai.prompt.0.content", json!("Be brief.")),
            kv("gen_ai.prompt.1.role", json!("user")),
            kv("gen_ai.prompt.1.content", json!("Hi")),
            kv("gen_ai.completion.0.role", json!("assistant")),
            kv("gen_ai.completion.0.content", json!("Hello!")),
            kv("gen_ai.completion.0.finish_reason", json!("stop")),
            kv("gen_ai.usage.prompt_tokens", json!(12)),
            kv("gen_ai.usage.completion_tokens", json!(3)),
            kv("llm.usage.total_tokens", json!(15)),
        ],
        json!([]),
        json!({}),
    );
    let p = &decode_traces(&body, Some("application/json")).unwrap()[0].payload;
    assert_eq!(p["provider"], "openai");
    assert_eq!(p["messages"], json!([{"role": "system", "content": "Be brief."}, {"role": "user", "content": "Hi"}]));
    assert_eq!(p["output"][0]["finish_reason"], "stop");
    assert_eq!(p["usage"], json!({"input": 12, "output": 3, "total": 15}));
}

#[test]
fn event_based_messages() {
    let body = traces_json(
        vec![kv("gen_ai.system", json!("anthropic")), kv("gen_ai.request.model", json!("claude-haiku-5-5"))],
        json!([
            { "name": "gen_ai.system.message", "timeUnixNano": "1", "attributes": [kv("content", json!("You are terse."))] },
            { "name": "gen_ai.user.message", "timeUnixNano": "2", "attributes": [kv("content", json!("Ping"))] },
            { "name": "gen_ai.choice", "timeUnixNano": "3", "attributes": [kv("message", json!(r#"{"content":"Pong"}"#)), kv("finish_reason", json!("end_turn"))] }
        ]),
        json!({}),
    );
    let p = &decode_traces(&body, Some("application/json")).unwrap()[0].payload;
    assert_eq!(p["messages"], json!([{"role": "system", "content": "You are terse."}, {"role": "user", "content": "Ping"}]));
    assert_eq!(p["output"], json!([{"role": "assistant", "content": "Pong", "finish_reason": "end_turn"}]));
}

#[test]
fn tool_spans_db_spans_errors_and_exceptions() {
    let tool = traces_json(
        vec![
            kv("gen_ai.operation.name", json!("execute_tool")),
            kv("gen_ai.tool.name", json!("get_weather")),
            kv("gen_ai.tool.call.arguments", json!(r#"{"city":"Lisbon"}"#)),
        ],
        json!([]),
        json!({}),
    );
    let e = &decode_traces(&tool, Some("application/json")).unwrap()[0];
    assert_eq!((e.kind.as_str(), &e.payload["args"]["city"]), ("agent.tool_call", &json!("Lisbon")));

    let db = traces_json(vec![kv("db.system.name", json!("postgresql")), kv("db.query.text", json!("select 1"))], json!([]), json!({}));
    let e = &decode_traces(&db, Some("application/json")).unwrap()[0];
    assert_eq!(e.kind, "sql.query");
    assert_eq!(e.payload["conn"], "postgresql");

    let failed = traces_json(
        vec![kv("http.route", json!("/pay"))],
        json!([{ "name": "exception", "timeUnixNano": "1795770000500000000", "attributes": [
            kv("exception.type", json!("ValueError")), kv("exception.message", json!("bad amount")), kv("exception.stacktrace", json!("Traceback…"))
        ]}]),
        json!({ "code": 2, "message": "boom" }),
    );
    let out = decode_traces(&failed, Some("application/json")).unwrap();
    // The exception comes first and carries the failure; the span is part of the call tree.
    assert_eq!(out[0].kind, "core.exception");
    assert_eq!(out[0].payload["class"], "ValueError");
    assert_eq!(out[0].parent.as_deref(), Some("otel-eee19b7ec3c1b174"));
    assert_eq!(out[1].kind, "core.measure");
    assert_eq!(out[1].meta.level, None);
    assert_eq!(out[1].payload["error"], "boom");
    assert_eq!(out[1].payload["span_kind"], "client");
}

fn sv(s: &str) -> Option<proto::AnyValue> {
    Some(proto::AnyValue { value: Some(any_value::Value::StringValue(s.into())) })
}

fn pkv(k: &str, v: Option<proto::AnyValue>) -> proto::KeyValue {
    proto::KeyValue { key: k.into(), value: v }
}

#[test]
fn protobuf_traces_decode_like_json() {
    let req = proto::ExportTraceServiceRequest {
        resource_spans: vec![proto::ResourceSpans {
            resource: Some(proto::Resource { attributes: vec![pkv("service.name", sv("api"))] }),
            scope_spans: vec![proto::ScopeSpans {
                scope: Some(proto::InstrumentationScope { name: "s".into(), version: "1".into() }),
                spans: vec![proto::Span {
                    trace_id: vec![0xab; 16],
                    span_id: vec![0x01; 8],
                    parent_span_id: vec![],
                    name: "chat".into(),
                    kind: 3,
                    start_time_unix_nano: 1_000_000_000,
                    end_time_unix_nano: 1_500_000_000,
                    attributes: vec![
                        pkv("gen_ai.system", sv("openai")),
                        pkv("gen_ai.request.model", sv("gpt-5")),
                        pkv("gen_ai.usage.input_tokens", Some(proto::AnyValue { value: Some(any_value::Value::IntValue(40)) })),
                        pkv("gen_ai.request.temperature", Some(proto::AnyValue { value: Some(any_value::Value::DoubleValue(0.5)) })),
                    ],
                    events: vec![],
                    status: None,
                }],
            }],
        }],
    };
    let bytes = req.encode_to_vec();
    let e = &decode_traces(&bytes, Some("application/x-protobuf")).unwrap()[0];
    assert_eq!(e.kind, "llm.call");
    assert_eq!(e.run.as_deref(), Some(&*format!("otel-{}", "ab".repeat(16))));
    assert_eq!(e.parent, None);
    assert_eq!(e.payload["usage"]["input"], 40);
    assert_eq!(e.payload["params"]["temperature"], 0.5);
    assert_eq!(e.payload["latency_ms"], 500.0);
    assert_eq!(e.project.as_deref(), Some("api"));
}

#[test]
fn logs_json_and_protobuf() {
    let body = serde_json::to_vec(&json!({
        "resourceLogs": [{
            "resource": { "attributes": [kv("service.name", json!("worker"))] },
            "scopeLogs": [{ "scope": { "name": "app" }, "logRecords": [
                { "timeUnixNano": "1795770000000000000", "severityNumber": 17, "severityText": "ERROR",
                  "body": { "stringValue": "job failed" }, "attributes": [kv("job", json!("sync"))],
                  "traceId": "5b8efff798038103d269b633813fc60c", "spanId": "eee19b7ec3c1b174" },
                { "severityNumber": 9, "body": { "kvlistValue": { "values": [kv("a", json!(1))] } } }
            ]}]
        }]
    }))
    .unwrap();
    let out = decode_logs(&body, Some("application/json")).unwrap();
    assert_eq!(out[0].kind, "core.log");
    assert_eq!(out[0].meta.level, Some(Level::Error));
    assert_eq!(out[0].payload, json!({"message": "job failed", "fields": {"job": "sync"}, "logger": "app"}));
    assert_eq!(out[0].parent.as_deref(), Some("otel-eee19b7ec3c1b174"));
    assert_eq!(out[0].run.as_deref(), Some("otel-5b8efff798038103d269b633813fc60c"));
    assert_eq!(out[0].meta.extra.get("handled"), Some(&json!(true)));
    // INFO outside a trace is not kept: Glint is not a log store.
    assert_eq!(out.len(), 1);

    let req = proto::ExportLogsServiceRequest {
        resource_logs: vec![proto::ResourceLogs {
            resource: None,
            scope_logs: vec![proto::ScopeLogs {
                scope: None,
                log_records: vec![proto::LogRecord { severity_number: 13, body: sv("slow"), trace_id: vec![1; 16], ..Default::default() }],
            }],
        }],
    };
    let out = decode_logs(&req.encode_to_vec(), None).unwrap();
    assert_eq!((out[0].payload["message"].as_str(), out[0].meta.level), (Some("slow"), Some(Level::Warn)));
}

#[test]
fn bad_inputs() {
    assert!(matches!(decode_traces(b"x", Some("text/plain")), Err(OtlpError::ContentType(_))));
    assert!(matches!(decode_traces(b"{", Some("application/json")), Err(OtlpError::Json(_))));
    assert!(matches!(decode_traces(&[0xff, 0xff, 0xff], Some("application/x-protobuf")), Err(OtlpError::Protobuf(_))));
    assert!(decode_traces(b"{}", Some("application/json")).unwrap().is_empty());
}

#[test]
fn stack_text_becomes_frames() {
    let py = "Traceback (most recent call last):\n  File \"/app/checkout.py\", line 42, in charge\n    pay()\n  File \"/venv/lib/python3.14/site-packages/stripe/api.py\", line 9, in pay\n    raise ValueError\nValueError: card declined";
    let f = frames_from_text(py);
    assert_eq!(f[0], json!({"file": "/venv/lib/python3.14/site-packages/stripe/api.py", "line": 9, "fn": "pay", "vendor": true}));
    assert_eq!(f[1], json!({"file": "/app/checkout.py", "line": 42, "fn": "charge", "vendor": false}));
    let js = "TypeError: x\n    at renderTotal (/app/src/cart.ts:88:12)\n    at /app/node_modules/react/index.js:1:2";
    let f = frames_from_text(js);
    assert_eq!(f[0], json!({"file": "/app/src/cart.ts", "line": 88, "fn": "renderTotal", "vendor": false}));
    assert_eq!(f[1]["vendor"], true);
    assert!(frames_from_text("no trace here").is_empty());
}

// ------------------------------------------------------------------ any language through OTel

fn res(lang: &str, service: &str) -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    m.insert("service.name".into(), json!(service));
    m.insert("telemetry.sdk.language".into(), json!(lang));
    m
}

fn span(id: &str, parent: Option<&str>, name: &str, kind: i64, attrs: Value) -> Span {
    Span {
        trace_id: "t1".into(),
        span_id: id.into(),
        parent: parent.map(str::to_owned),
        name: name.into(),
        kind,
        start_ns: 1_795_770_000_000_000_000,
        end_ns: 1_795_770_000_250_000_000,
        attrs: attrs.as_object().cloned().unwrap_or_default(),
        resource: res("go", "shop"),
        scope: "go.opentelemetry.io/contrib/instrumentation/net/http/otelhttp".into(),
        ..Span::default()
    }
}

fn exception_event(class: &str, msg: &str, stack: &str) -> SpanEvent {
    SpanEvent {
        name: "exception".into(),
        time_ns: 1_795_770_000_100_000_000,
        attrs: json!({ "exception.type": class, "exception.message": msg, "exception.stacktrace": stack }).as_object().cloned().unwrap(),
    }
}

#[test]
fn a_request_trace_becomes_a_run_like_a_framework_request() {
    let mut root = span("r", None, "GET /orders/{id}", 2, json!({
        "http.request.method": "GET", "http.route": "/orders/{id}", "url.path": "/orders/7", "http.response.status_code": 500,
    }));
    root.end_ns += 1_000_000;
    let mut inner = span("c", Some("r"), "loadOrder", 1, json!({ "code.filepath": "/Users/me/shop/orders.go", "code.lineno": 31 }));
    inner.status_code = 2;
    inner.events.push(exception_event("*errors.errorString", "order 7 not found", "goroutine 7 [running]:\nmain.loadOrder(0x7)\n\t/Users/me/shop/orders.go:31 +0x1d0\nnet/http.HandlerFunc.ServeHTTP(...)\n\t/opt/homebrew/Cellar/go/1.27.1/libexec/src/net/http/server.go:2294 +0x38\n"));
    let db = span("d", Some("c"), "SELECT orders", 3, json!({ "db.system.name": "postgresql", "db.query.text": "SELECT * FROM orders WHERE id = $1" }));
    let call = span("h", Some("c"), "GET", 3, json!({ "http.request.method": "GET", "url.full": "https://pay.example/v1/charge?x=1", "http.response.status_code": 503 }));
    // The root arrives first in the export; it is still sent last.
    let out = map::spans(&[root, inner, db, call]);
    let kinds: Vec<&str> = out.iter().map(|e| e.kind.as_str()).collect();
    // Children by end time (ties keep the export's order), then the root.
    assert_eq!(kinds, ["core.exception", "core.measure", "sql.query", "http.request", "core.measure"]);
    let (x, inner, sql, call, root) = (&out[0], &out[1], &out[2], &out[3], &out[4]);

    assert_eq!((sql.payload["sql"].as_str(), sql.payload["duration_ms"].as_f64()), (Some("SELECT * FROM orders WHERE id = $1"), Some(250.0)));
    assert_eq!(sql.parent.as_deref(), Some("otel-c"));

    assert_eq!((call.payload["status"].as_u64(), call.meta.level), (Some(503), Some(Level::Error)));
    assert_eq!(call.payload["url"], "https://pay.example/v1/charge?x=1");

    assert_eq!(x.payload["class"], "*errors.errorString");
    assert_eq!(x.origin.file.as_deref(), Some("/Users/me/shop/orders.go"));
    assert_eq!(x.origin.line, Some(31));
    assert_eq!(x.payload["frames"][1]["vendor"], true);

    // The span the exception was thrown in is in the tree, not a second failure.
    assert_eq!((inner.payload["name"].as_str(), inner.meta.level), (Some("loadOrder"), None));

    assert_eq!(root.parent, None);
    assert_eq!(root.run.as_deref(), Some("otel-t1"));
    assert_eq!(root.payload["name"], "GET /orders/{id} → 500");
    assert_eq!((root.payload["method"].as_str(), root.payload["route"].as_str(), root.payload["status"].as_u64()), (Some("GET"), Some("/orders/{id}"), Some(500)));
    assert_eq!(root.payload["url"], "/orders/7");
    assert_eq!(root.payload["duration_ms"], 251.0);
    assert_eq!((root.meta.label.as_deref(), root.meta.level), (Some("Go (OpenTelemetry)"), Some(Level::Error)));
    assert_eq!((root.project.as_deref(), root.origin.lang.as_deref(), root.origin.runtime.as_deref()), (Some("shop"), Some("go"), Some("go")));
}

#[test]
fn error_status_without_an_exception_is_the_failure() {
    let mut s = span("a", Some("r"), "charge", 1, json!({}));
    s.status_code = 2;
    s.status_message = "card declined".into();
    let out = map::spans(&[s]);
    assert_eq!((out[0].kind.as_str(), out[0].meta.level), ("core.measure", Some(Level::Error)));
    assert_eq!(out[0].payload["error"], "card declined");
    // A client 4xx is a warning, like the SDKs' outgoing calls; a 2xx call is just part of the tree.
    let c404 = span("b", Some("r"), "GET", 3, json!({ "http.method": "GET", "http.url": "http://api.test/x", "http.status_code": 404 }));
    let c200 = span("c", Some("r"), "GET", 3, json!({ "http.method": "GET", "http.url": "http://api.test/y", "http.status_code": 200 }));
    let out = map::spans(&[c404, c200]);
    assert_eq!((out[0].kind.as_str(), out[0].meta.level), ("http.request", Some(Level::Warn)));
    assert_eq!((out[1].kind.as_str(), out[1].payload["name"].as_str(), out[1].meta.level), ("core.measure", Some("GET api.test/y → 200"), None));
}

#[test]
fn an_exception_recorded_on_every_span_it_crossed_is_kept_once() {
    let stack = "java.lang.IllegalStateException: cart 42 is empty\n\tat com.shop.CartService.total(CartService.java:31)";
    let mut inner = span("c", Some("r"), "CartService.total", 1, json!({}));
    inner.events.push(exception_event("java.lang.IllegalStateException", "cart 42 is empty", stack));
    let mut root = span("r", None, "GET /cart", 2, json!({ "http.request.method": "GET", "http.route": "/cart", "http.response.status_code": 500 }));
    root.events.push(exception_event("java.lang.IllegalStateException", "cart 42 is empty", stack));
    root.resource = res("java", "unknown_service:java");
    let out = map::spans(&[inner, root]);
    assert_eq!(out.iter().filter(|e| e.kind == "core.exception").count(), 1);
    let root = out.last().unwrap();
    assert_eq!(root.meta.label.as_deref(), Some("Java (OpenTelemetry)"));
    // The SDK's placeholder name is no project: the normaliser finds the repository instead.
    assert_eq!(root.project, None);
}

#[test]
fn the_project_folder_comes_from_the_resource() {
    let mut s = span("a", None, "job", 1, json!({}));
    s.resource.insert("process.executable.path".into(), json!("/Users/me/shop/bin/worker"));
    assert_eq!(map::spans(&[s.clone()])[0].origin.cwd.as_deref(), Some("/Users/me/shop/bin"));
    for temp in ["/var/folders/x/T/go-build123/b001/exe/main", "/usr/bin/java", "/opt/homebrew/bin/ruby"] {
        s.resource.insert("process.executable.path".into(), json!(temp));
        assert_eq!(map::spans(&[s.clone()])[0].origin.cwd, None, "{temp}");
    }
}

fn log_rec(sev: i64, body: &str, trace: Option<&str>, attrs: Value) -> LogRec {
    LogRec {
        severity_number: sev,
        body: json!(body),
        trace_id: trace.map(str::to_owned),
        span_id: trace.map(|_| "c".to_owned()),
        attrs: attrs.as_object().cloned().unwrap_or_default(),
        resource: res("java", "shop"),
        scope: "com.shop.CartService".into(),
        ..LogRec::default()
    }
}

#[test]
fn logs_errors_are_handled_failures_and_the_rest_only_inside_a_run() {
    let logs = [
        log_rec(17, "payment failed", None, json!({})),
        log_rec(17, "could not total cart", Some("t1"), json!({
            "exception.type": "java.lang.IllegalStateException", "exception.message": "cart 42 is empty",
            "exception.stacktrace": "java.lang.IllegalStateException: cart 42 is empty\n\tat com.shop.CartService.total(CartService.java:31)\n\tat java.base/java.lang.Thread.run(Thread.java:1583)",
        })),
        log_rec(9, "cart loaded", Some("t1"), json!({})),
        log_rec(9, "started in 2 s", None, json!({})),
        log_rec(5, "cache miss", Some("t1"), json!({})),
    ];
    let out = map::logs(&logs);
    assert_eq!(out.len(), 3);
    assert_eq!((out[0].kind.as_str(), out[0].meta.level), ("core.log", Some(Level::Error)));
    assert_eq!(out[0].meta.extra.get("handled"), Some(&json!(true)));
    let x = &out[1];
    assert_eq!((x.kind.as_str(), x.meta.label.as_deref()), ("core.exception", Some("logged")));
    assert_eq!(x.meta.extra.get("handled"), Some(&json!(true)));
    assert_eq!(x.payload["message"], "cart 42 is empty");
    assert_eq!(x.payload["context"]["log"], "could not total cart");
    assert_eq!(x.origin.file.as_deref(), Some("com/shop/CartService.java"));
    assert_eq!(x.run.as_deref(), Some("otel-t1"));
    assert_eq!((out[2].payload["message"].as_str(), out[2].meta.level), (Some("cart loaded"), Some(Level::Info)));

    // Never a flood: a run keeps a bounded number of its lower records per export.
    let many: Vec<LogRec> = (0..500).map(|i| log_rec(9, &format!("row {i}"), Some("t1"), json!({}))).collect();
    assert_eq!(map::logs(&many).len(), 100);
}

#[test]
fn stacks_of_every_runtime() {
    let java = "java.lang.IllegalStateException: cart 42 is empty\n\tat com.shop.CartService.total(CartService.java:31)\n\tat app//com.shop.Handler$1.handle(Handler.kt:18)\n\tat jdk.httpserver/sun.net.httpserver.Filter$Chain.doFilter(Filter.java:98)\n\tat java.base/java.lang.Thread.run(Thread.java:1583)\n\tat com.shop.Gen.x(Native Method)\nCaused by: java.lang.ArithmeticException: / by zero\n\tat com.shop.Other.x(Other.java:5)\n\t... 4 more";
    let f = frames_from_text(java);
    assert_eq!(f.len(), 4);
    assert_eq!(f[0], json!({"file": "com/shop/CartService.java", "line": 31, "fn": "com.shop.CartService.total", "vendor": false}));
    assert_eq!((f[1]["file"].as_str(), f[1]["vendor"].as_bool()), (Some("com/shop/Handler.kt"), Some(false)));
    assert_eq!((f[2]["vendor"].as_bool(), f[3]["vendor"].as_bool()), (Some(true), Some(true)));

    let dotnet = "System.InvalidOperationException: Cart 42 is empty\n   at Shop.CartService.Total(Int32 id) in /src/Shop/CartService.cs:line 31\n   at Microsoft.AspNetCore.Routing.EndpointMiddleware.Invoke(HttpContext httpContext)\n   at System.Linq.Enumerable.Sum(IEnumerable`1 source) in /_/src/System.Linq/Sum.cs:line 9\n   at Shop.Program.<>c.<Main>b__0_0() in /src/Shop/Program.cs:line 12";
    let f = frames_from_text(dotnet);
    assert_eq!(f[0], json!({"file": "/src/Shop/CartService.cs", "line": 31, "fn": "Shop.CartService.Total", "vendor": false}));
    assert_eq!((f.len(), f[1]["vendor"].as_bool(), f[2]["line"].as_u64()), (3, Some(true), Some(12)));

    let go = "goroutine 7 [running]:\nruntime/debug.Stack()\n\t/opt/homebrew/Cellar/go/1.27.1/libexec/src/runtime/debug/stack.go:26 +0x64\ngo.opentelemetry.io/otel/sdk/trace.recordStackTrace()\n\t/Users/me/go/pkg/mod/go.opentelemetry.io/otel/sdk@v1.38.0/trace/span.go:532 +0x24\nmain.(*Cart).Total(0x1400012c000, {0x1, 0x2})\n\t/Users/me/shop/cart.go:42 +0x1d0\nnet/http.HandlerFunc.ServeHTTP(...)\n\t/opt/homebrew/Cellar/go/1.27.1/libexec/src/net/http/server.go:2294 +0x38\ncreated by net/http.(*Server).Serve in goroutine 1\n\t/opt/homebrew/Cellar/go/1.27.1/libexec/src/net/http/server.go:3454 +0x3d8";
    let f = frames_from_text(go);
    assert_eq!(f.len(), 4);
    assert_eq!((f[0]["vendor"].as_bool(), f[1]["vendor"].as_bool()), (Some(true), Some(true)));
    assert_eq!(f[2], json!({"file": "/Users/me/shop/cart.go", "line": 42, "fn": "main.(*Cart).Total", "vendor": false}));
    assert_eq!(f[3]["vendor"], true);

    let ruby = "/app/cart.rb:42:in 'Cart#total': cart empty (RuntimeError)\n\tfrom /usr/lib/ruby/gems/3.3.0/gems/rack-3.0.0/lib/rack/builder.rb:9:in `call'\n\tfrom /app/app.rb:7:in 'block in <main>'";
    let f = frames_from_text(ruby);
    assert_eq!(f[0], json!({"file": "/app/cart.rb", "line": 42, "fn": "Cart#total", "vendor": false}));
    assert_eq!((f[1]["fn"].as_str(), f[1]["vendor"].as_bool()), (Some("call"), Some(true)));
    assert_eq!(f[2]["fn"], "block in <main>");
}
