//! Spans and log records → envelopes.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use glint_protocol::{IncomingEnvelope, Level, Meta, Origin};
use serde_json::{Map, Value, json};

use super::decode::{LogRec, Span, SpanEvent};
use super::stack;
use crate::agent::clip_value;

const SPAN_KINDS: [&str; 6] = ["unspecified", "internal", "server", "client", "producer", "consumer"];

/// Spans of one export → envelopes. A whole batch at once, so an exception recorded on every span
/// it passed through is kept once, and the root of a trace is sent after its children: a run is
/// named by its last event, the request's root `core.measure`, like a framework run.
pub fn spans(all: &[Span]) -> Vec<IncomingEnvelope> {
    // Traces in this batch with a recorded exception: their spans' error status is that exception.
    let with_exception: HashSet<&str> =
        all.iter().filter(|s| s.events.iter().any(|e| e.name == "exception")).map(|s| s.trace_id.as_str()).collect();
    let mut order: Vec<&Span> = all.iter().collect();
    order.sort_by_key(|s| (s.parent.is_none(), s.end_ns));
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for s in order {
        // Exceptions first: the span they were thrown in is "done" after them, as in a framework run.
        let mut thrown: Vec<&SpanEvent> = s.events.iter().filter(|e| e.name == "exception").collect();
        thrown.sort_by_key(|e| e.time_ns);
        for ev in thrown {
            let class = str_attr(&ev.attrs, &["exception.type"]).unwrap_or("Exception");
            let message = str_attr(&ev.attrs, &["exception.message"]).unwrap_or("");
            if !seen.insert((s.trace_id.clone(), class.to_owned(), message.to_owned())) {
                continue;
            }
            out.push(exception(s, ev, class, message));
        }
        out.push(one(s, with_exception.contains(s.trace_id.as_str())));
    }
    out
}

fn exception(s: &Span, ev: &SpanEvent, class: &str, message: &str) -> IncomingEnvelope {
    let stack = str_attr(&ev.attrs, &["exception.stacktrace"]);
    let frames = stack.map(stack::frames).unwrap_or_default();
    let mut p = json!({ "class": class, "message": message, "frames": frames, "stacktrace": stack });
    if ev.attrs.get("exception.escaped") == Some(&Value::Bool(false)) {
        p["context"] = json!({ "escaped": false });
    }
    let mut x = envelope(s, "core.exception", p);
    x.ts = (ev.time_ns > 0).then(|| ts(ev.time_ns)).or(x.ts);
    x.parent = Some(format!("otel-{}", s.span_id));
    // Located where it was thrown: the first frame of the app's own code.
    if let Some(f) = frames.iter().find(|f| f["vendor"] == false) {
        x.origin.file = f["file"].as_str().map(str::to_owned);
        x.origin.line = f["line"].as_u64().and_then(|l| u32::try_from(l).ok());
        x.origin.function = f["fn"].as_str().map(str::to_owned);
    }
    x
}

/// One span → one envelope, by what it describes.
fn one(s: &Span, trace_has_exception: bool) -> IncomingEnvelope {
    let a = &s.attrs;
    let is_gen_ai = a.keys().any(|k| {
        matches!(k.as_str(), "gen_ai.operation.name" | "gen_ai.system" | "gen_ai.provider.name" | "gen_ai.request.model")
    });
    let http = Http::of(s);
    // An error status is the failure when no exception tells more; the root of a request that
    // failed always says so (a 5xx, or a job that failed), like a framework's root measure.
    let failed = s.status_code == 2 || http.as_ref().is_some_and(|h| h.status >= 500 && s.kind == 2);
    let error_level = |root: bool| (failed && (root || !trace_has_exception)).then_some(Level::Error);
    let (kind, payload, label, level) = if is_gen_ai {
        gen_ai(s)
    } else if let Some(sql) = str_attr(a, &["db.query.text", "db.statement"]) {
        let mut p = json!({ "sql": sql, "duration_ms": duration_ms(s) });
        put(&mut p, "conn", str_attr(a, &["db.system.name", "db.system"]).map(|c| json!(c)));
        put(&mut p, "db", str_attr(a, &["db.namespace", "db.name"]).map(|c| json!(c)));
        put(&mut p, "rows", a.get("db.response.returned_rows").or_else(|| a.get("db.rows_affected")).and_then(as_number));
        if s.status_code == 2 {
            p["error"] = json!(if s.status_message.is_empty() { "query failed" } else { &s.status_message });
        }
        ("sql.query".to_owned(), p, None, (s.status_code == 2).then_some(Level::Error))
    } else if let Some(h) = http.as_ref().filter(|h| s.kind == 3 && (h.status >= 400 || s.status_code == 2)) {
        // An outgoing call that failed, as the framework integrations report one.
        let mut p = json!({ "method": h.method, "url": h.url, "duration_ms": duration_ms(s) });
        if h.status > 0 {
            p["status"] = json!(h.status);
        }
        let error = str_attr(a, &["error.type"]).map(str::to_owned).or_else(|| (!s.status_message.is_empty()).then(|| s.status_message.clone()));
        put(&mut p, "error", error.map(Value::String));
        let level = if (400..500).contains(&h.status) { Level::Warn } else { Level::Error };
        ("http.request".to_owned(), p, None, Some(level))
    } else {
        let root = s.parent.is_none();
        let name = http.as_ref().map_or_else(|| s.name.clone(), |h| h.name(s));
        let mut p = json!({
            "name": name,
            "duration_ms": duration_ms(s),
            "span_kind": SPAN_KINDS.get(usize::try_from(s.kind).unwrap_or(0)).copied().unwrap_or("unspecified"),
        });
        if let Some(h) = &http {
            p["method"] = json!(h.method);
            let url = if s.kind == 2 { absolute_url(a, &h.url) } else { h.url.clone() };
            put(&mut p, "url", (!url.is_empty()).then(|| json!(url)));
            if s.kind == 2 {
                put(&mut p, "request", request_headers(a));
            }
            put(&mut p, "route", h.route.as_ref().map(|r| json!(r)));
            if h.status > 0 {
                p["status"] = json!(h.status);
            }
        }
        if s.status_code == 2 {
            p["error"] = json!(if s.status_message.is_empty() { "error" } else { &s.status_message });
        }
        let attrs: Map<String, Value> = a.iter().filter(|(k, _)| !k.starts_with("code.")).map(|(k, v)| (k.clone(), v.clone())).collect();
        if !attrs.is_empty() {
            p["attributes"] = clip_value(&Value::Object(attrs));
        }
        let events: Vec<Value> = s.events.iter().filter(|e| e.name != "exception").map(|e| json!({ "name": e.name, "attributes": e.attrs })).collect();
        if !events.is_empty() {
            p["events"] = clip_value(&Value::Array(events));
        }
        let label = root.then(|| runtime_label(&s.resource));
        ("core.measure".to_owned(), p, label, error_level(root))
    };
    let mut e = envelope(s, &kind, payload);
    e.id = Some(format!("otel-{}", s.span_id));
    e.meta = Meta { label, level, ..Meta::default() };
    e
}


/// What an HTTP span says, in the current conventions or the older ones.
struct Http {
    method: String,
    url: String,
    route: Option<String>,
    status: u64,
}

impl Http {
    fn of(s: &Span) -> Option<Self> {
        let a = &s.attrs;
        let method = str_attr(a, &["http.request.method", "http.method"])?.to_owned();
        let status = ["http.response.status_code", "http.status_code"].iter().find_map(|k| a.get(*k)).and_then(|v| match v {
            Value::Number(n) => n.as_u64(),
            Value::String(t) => t.parse().ok(),
            _ => None,
        });
        let path = str_attr(a, &["url.path"]).map(|p| match str_attr(a, &["url.query"]) {
            Some(q) => format!("{p}?{q}"),
            None => p.to_owned(),
        });
        let url = str_attr(a, &["url.full", "http.url"])
            .map(str::to_owned)
            .or(path)
            .or_else(|| str_attr(a, &["http.target"]).map(str::to_owned))
            .unwrap_or_default();
        // Servers whose instrumentation knows the route but doesn't set `http.route` name the span
        // by it, `GET /orders/{id}` (the semantic conventions' span name).
        let named = (s.kind == 2)
            .then(|| s.name.strip_prefix(method.as_str()).and_then(|r| r.strip_prefix(' ')).filter(|r| r.starts_with('/')))
            .flatten()
            .map(str::to_owned);
        let route = str_attr(a, &["http.route"]).map(str::to_owned).or(named);
        Some(Self { method, url, route, status: status.unwrap_or(0) })
    }

    /// `GET /orders/{id} → 500` for a request; `GET api.example.com/v1/x → 200` for a call.
    fn name(&self, s: &Span) -> String {
        let target = if s.kind == 3 {
            let u = self.url.split(['?', '#']).next().unwrap_or("");
            u.split_once("://").map_or(u, |(_, rest)| rest).to_owned()
        } else {
            self.route.clone().unwrap_or_else(|| self.url.split(['?', '#']).next().unwrap_or("").to_owned())
        };
        let target = if target.is_empty() { s.name.clone() } else { target };
        if self.status > 0 { format!("{} {target} → {}", self.method, self.status) } else { format!("{} {target}", self.method) }
    }
}

/// The root measure's label: which runtime sent it, `Go (OpenTelemetry)`.
fn runtime_label(resource: &Map<String, Value>) -> String {
    let lang = match str_attr(resource, &["telemetry.sdk.language"]).unwrap_or("") {
        "go" => "Go",
        "java" => "Java",
        "dotnet" => ".NET",
        "ruby" => "Ruby",
        "rust" => "Rust",
        "python" => "Python",
        "nodejs" => "Node",
        "php" => "PHP",
        "cpp" => "C++",
        "erlang" => "Erlang",
        "swift" => "Swift",
        "webjs" => "Browser",
        "" => return "OpenTelemetry".to_owned(),
        other => return format!("{other} (OpenTelemetry)"),
    };
    format!("{lang} (OpenTelemetry)")
}

/// Log records of one export → envelopes. Glint is not a log store: records at ERROR and above
/// are failures the program caught and logged (`meta.handled`, like the SDKs' logger hooks); INFO
/// and WARN records are kept only inside a run (a trace), and at most [`RUN_LOGS`] of them per
/// trace and export; anything below INFO, or outside a trace, is dropped.
pub fn logs(all: &[LogRec]) -> Vec<IncomingEnvelope> {
    let mut per_trace: HashMap<&str, usize> = HashMap::new();
    let mut out = Vec::new();
    for l in all {
        let level = log_level(l);
        if level >= Some(Level::Error) {
            out.push(log_error(l, level));
            continue;
        }
        let gen_ai_event = l.event_name.starts_with("gen_ai.");
        let Some(trace) = l.trace_id.as_deref().filter(|_| level >= Some(Level::Info) || gen_ai_event) else { continue };
        let n = per_trace.entry(trace).or_default();
        if *n >= RUN_LOGS {
            continue;
        }
        *n += 1;
        out.push(log(l, level));
    }
    out
}

const RUN_LOGS: usize = 100;

fn log_level(l: &LogRec) -> Option<Level> {
    match l.severity_number {
        1..=4 => Some(Level::Trace),
        5..=8 => Some(Level::Debug),
        9..=12 => Some(Level::Info),
        13..=16 => Some(Level::Warn),
        17..=20 => Some(Level::Error),
        21..=24 => Some(Level::Fatal),
        _ => match l.severity_text.to_ascii_lowercase().as_str() {
            "warning" => Some(Level::Warn),
            "critical" | "severe" | "panic" => Some(Level::Fatal),
            t => Level::parse(t),
        },
    }
}

/// An error record: a `core.exception` (label `logged`) when it carries one (Java's
/// `log.error("…", e)`, .NET's `LogError(ex, …)`, Python's `logger.exception()`), else an error log.
fn log_error(l: &LogRec, level: Option<Level>) -> IncomingEnvelope {
    let mut e = log(l, level);
    e.meta.extra.insert("handled".into(), Value::Bool(true));
    let class = str_attr(&l.attrs, &["exception.type"]);
    let stack = str_attr(&l.attrs, &["exception.stacktrace"]);
    if class.is_none() && stack.is_none() {
        return e;
    }
    let frames = stack.map(stack::frames).unwrap_or_default();
    let message = str_attr(&l.attrs, &["exception.message"]).map_or_else(|| e.payload["message"].clone(), |m| json!(m));
    let mut context = json!({ "log": e.payload["message"] });
    put(&mut context, "logger", (!l.scope.is_empty()).then(|| json!(l.scope)));
    e.kind = "core.exception".into();
    e.payload = json!({ "class": class.unwrap_or("Error"), "message": message, "frames": frames, "stacktrace": stack, "context": context });
    e.meta.label = Some("logged".into());
    if let Some(f) = frames.iter().find(|f| f["vendor"] == false) {
        e.origin.file = f["file"].as_str().map(str::to_owned);
        e.origin.line = f["line"].as_u64().and_then(|n| u32::try_from(n).ok());
        e.origin.function = f["fn"].as_str().map(str::to_owned);
    }
    e
}

fn log(l: &LogRec, level: Option<Level>) -> IncomingEnvelope {
    let message = match &l.body {
        Value::String(s) => s.clone(),
        Value::Null => l.event_name.clone(),
        other => other.to_string(),
    };
    // code.* and exception.* attributes become the origin and the exception, not fields.
    let mut fields: Map<String, Value> = l
        .attrs
        .iter()
        .filter(|(k, _)| !k.starts_with("code.") && !k.starts_with("exception."))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if !l.event_name.is_empty() {
        fields.insert("event_name".into(), json!(l.event_name));
    }
    let mut payload = json!({ "message": message });
    if !fields.is_empty() {
        payload["fields"] = clip_value(&Value::Object(fields));
    }
    if !l.scope.is_empty() {
        payload["logger"] = json!(l.scope);
    }
    IncomingEnvelope {
        v: None,
        id: None,
        ts: (l.time_ns > 0).then(|| ts(l.time_ns)),
        run: l.trace_id.as_ref().map(|t| format!("otel-{t}")),
        parent: l.span_id.as_ref().map(|s| format!("otel-{s}")),
        project: project(&l.resource),
        origin: origin(&l.resource, &l.attrs, &l.scope),
        kind: "core.log".into(),
        payload,
        meta: Meta {
            level,
            label: (!l.event_name.is_empty()).then(|| l.event_name.clone()),
            ..Meta::default()
        },
    }
}

/// `service.name`, unless it is the SDK's placeholder (`unknown_service:java`): then the
/// normaliser finds the git repository from `origin.cwd` like it does for the SDKs.
fn project(resource: &Map<String, Value>) -> Option<String> {
    str_attr(resource, &["service.name"]).filter(|n| !n.starts_with("unknown_service")).map(str::to_owned)
}
/// GenAI semantic conventions → `llm.call` (or agent kinds for tool and agent operations).
fn gen_ai(s: &Span) -> (String, Value, Option<String>, Option<Level>) {
    let a = &s.attrs;
    let op = str_attr(a, &["gen_ai.operation.name"]).unwrap_or("chat");
    match op {
        "execute_tool" => {
            let tool = str_attr(a, &["gen_ai.tool.name"]).unwrap_or("tool");
            let mut p = json!({ "tool": tool, "duration_ms": duration_ms(s), "status": if s.status_code == 2 { "error" } else { "done" } });
            put(&mut p, "args", a.get("gen_ai.tool.call.arguments").map(parse_json));
            put(&mut p, "result", a.get("gen_ai.tool.call.result").map(parse_json));
            put(&mut p, "tool_use_id", a.get("gen_ai.tool.call.id").cloned());
            ("agent.tool_call".into(), p, Some(tool.to_owned()), error_level(s))
        }
        "invoke_agent" | "create_agent" => {
            let name = str_attr(a, &["gen_ai.agent.name"]).unwrap_or("agent");
            let mut p = json!({ "status": op, "agent": name, "duration_ms": duration_ms(s) });
            put(&mut p, "model", a.get("gen_ai.request.model").cloned());
            ("agent.step".into(), p, Some(name.to_owned()), error_level(s))
        }
        _ => {
            let model = str_attr(a, &["gen_ai.request.model", "gen_ai.response.model"]);
            let (input, output) = messages(s);
            let mut usage = Map::new();
            for (key, names) in [
                ("input", &["gen_ai.usage.input_tokens", "gen_ai.usage.prompt_tokens", "llm.usage.prompt_tokens"][..]),
                ("output", &["gen_ai.usage.output_tokens", "gen_ai.usage.completion_tokens", "llm.usage.completion_tokens"][..]),
                (
                    "cache_read",
                    &["gen_ai.usage.cache_read.input_tokens", "gen_ai.usage.cache_read_input_tokens", "gen_ai.usage.cached_tokens"][..],
                ),
                (
                    "cache_write",
                    &["gen_ai.usage.cache_creation.input_tokens", "gen_ai.usage.cache_creation_input_tokens"][..],
                ),
                ("total", &["llm.usage.total_tokens", "gen_ai.usage.total_tokens"][..]),
            ] {
                if let Some(v) = names.iter().find_map(|n| a.get(*n)).and_then(as_number) {
                    usage.insert(key.into(), v);
                }
            }
            let mut p = json!({
                "operation": op,
                "provider": str_attr(a, &["gen_ai.provider.name", "gen_ai.system"]),
                "model": model,
                "messages": input,
                "output": output,
                "usage": usage,
                "latency_ms": duration_ms(s),
            });
            put(&mut p, "response_model", a.get("gen_ai.response.model").cloned());
            put(&mut p, "response_id", a.get("gen_ai.response.id").cloned());
            put(&mut p, "stop_reason", a.get("gen_ai.response.finish_reasons").cloned());
            put(&mut p, "system", a.get("gen_ai.system_instructions").map(parse_json));
            put(&mut p, "tools", a.get("gen_ai.tool.definitions").map(parse_json));
            put(&mut p, "cost_usd", ["gen_ai.usage.cost", "llm.usage.cost", "gen_ai.cost"].iter().find_map(|n| a.get(*n)).and_then(as_number));
            let params: Map<String, Value> = a
                .iter()
                .filter_map(|(k, v)| k.strip_prefix("gen_ai.request.").filter(|k| *k != "model").map(|k| (k.to_owned(), v.clone())))
                .collect();
            if !params.is_empty() {
                p["params"] = Value::Object(params);
            }
            if s.status_code == 2 {
                p["error"] = json!(if s.status_message.is_empty() { "error" } else { &s.status_message });
            }
            ("llm.call".into(), clip_value(&p), model.map(str::to_owned), error_level(s))
        }
    }
}

/// Input and output messages, from whichever convention the instrumentation used.
fn messages(s: &Span) -> (Value, Value) {
    let a = &s.attrs;
    // 1. Current semconv: JSON in gen_ai.input.messages / gen_ai.output.messages.
    if a.contains_key("gen_ai.input.messages") || a.contains_key("gen_ai.output.messages") {
        return (
            a.get("gen_ai.input.messages").map(parse_json).unwrap_or(json!([])),
            a.get("gen_ai.output.messages").map(parse_json).unwrap_or(json!([])),
        );
    }
    // 2. Span events: gen_ai.user.message, gen_ai.system.message, …, gen_ai.choice.
    let mut input = Vec::new();
    let mut output = Vec::new();
    for e in &s.events {
        if let Some(role) = e.name.strip_prefix("gen_ai.").and_then(|r| r.strip_suffix(".message")) {
            let content = e.attrs.get("content").map(parse_json).or_else(|| e.attrs.get("gen_ai.event.content").map(parse_json));
            input.push(json!({ "role": role, "content": content.unwrap_or(Value::Null) }));
        } else if e.name == "gen_ai.choice" {
            let msg = e.attrs.get("message").map(parse_json).unwrap_or_else(|| json!({ "content": e.attrs.get("content").cloned() }));
            let mut m = json!({ "role": "assistant" });
            if let Value::Object(o) = msg {
                for (k, v) in o {
                    m[k] = v;
                }
            }
            put(&mut m, "finish_reason", e.attrs.get("finish_reason").cloned());
            output.push(m);
        }
    }
    if !input.is_empty() || !output.is_empty() {
        return (Value::Array(input), Value::Array(output));
    }
    // 3. OpenLLMetry: gen_ai.prompt.<i>.role / .content, gen_ai.completion.<i>.role / .content.
    (indexed(a, "gen_ai.prompt."), indexed(a, "gen_ai.completion."))
}

fn indexed(a: &Map<String, Value>, prefix: &str) -> Value {
    let mut by_index: BTreeMap<u32, Map<String, Value>> = BTreeMap::new();
    for (k, v) in a {
        let Some(rest) = k.strip_prefix(prefix) else { continue };
        let Some((i, field)) = rest.split_once('.') else { continue };
        let Ok(i) = i.parse::<u32>() else { continue };
        by_index.entry(i).or_default().insert(field.to_owned(), v.clone());
    }
    Value::Array(by_index.into_values().map(Value::Object).collect())
}

fn envelope(s: &Span, kind: &str, payload: Value) -> IncomingEnvelope {
    IncomingEnvelope {
        v: None,
        id: None,
        ts: (s.start_ns > 0).then(|| ts(s.start_ns)),
        run: Some(format!("otel-{}", s.trace_id)),
        parent: s.parent.as_ref().map(|p| format!("otel-{p}")),
        project: project(&s.resource),
        origin: origin(&s.resource, &s.attrs, &s.scope),
        kind: kind.into(),
        payload,
        meta: Meta::default(),
    }
}

fn origin(resource: &Map<String, Value>, attrs: &Map<String, Value>, scope: &str) -> Origin {
    let r = |keys: &[&str]| str_attr(resource, keys).map(str::to_owned);
    let mut extra = Map::new();
    extra.insert("via".into(), json!("otlp"));
    if !scope.is_empty() {
        extra.insert("scope".into(), json!(scope));
    }
    let runtime = match (r(&["process.runtime.name"]), r(&["process.runtime.version"])) {
        (Some(n), Some(v)) => Some(format!("{n} {v}")),
        (n, v) => n.or(v).or_else(|| r(&["telemetry.sdk.language"])),
    };
    Origin {
        cwd: cwd(resource),
        lang: r(&["telemetry.sdk.language"]),
        runtime,
        sdk: r(&["telemetry.sdk.version"]).map(|v| format!("{}/{v}", r(&["telemetry.sdk.name"]).unwrap_or_else(|| "opentelemetry".into()))),
        file: str_attr(attrs, &["code.file.path", "code.filepath"]).map(str::to_owned),
        line: attrs
            .get("code.line.number")
            .or_else(|| attrs.get("code.lineno"))
            .and_then(Value::as_u64)
            .and_then(|l| u32::try_from(l).ok()),
        function: str_attr(attrs, &["code.function.name", "code.function"]).map(str::to_owned),
        host: r(&["host.name"]),
        pid: resource.get("process.pid").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok()),
        extra,
        ..Origin::default()
    }
}

/// The program's folder, so the normaliser can name the project after its git repository: the
/// working directory when the resource says it, else the folder of the executable unless that is
/// a temporary build (`go run`) or a runtime's own (`/usr/bin/java`).
fn cwd(resource: &Map<String, Value>) -> Option<String> {
    if let Some(d) = str_attr(resource, &["process.working_directory", "process.cwd"]) {
        return Some(d.to_owned());
    }
    let exe = str_attr(resource, &["process.executable.path"])?;
    let dir = std::path::Path::new(exe).parent()?.to_str()?;
    let system = ["/var/folders/", "/private/", "/tmp/", "/usr/", "/bin/", "/sbin/", "/opt/homebrew/", "/Library/", "/System/", "/nix/"];
    let absolute = dir.starts_with('/') || dir.contains(":\\");
    let temporary = system.iter().any(|t| dir.starts_with(t)) || ["go-build", "\\Windows\\", "Program Files"].iter().any(|t| dir.contains(t));
    (absolute && !temporary).then(|| dir.to_owned())
}

/// A server span's URL with scheme and host when the span gives only the path (`url.path`,
/// `http.target`), so the request can be replayed (PROTOCOL.md §7.3).
fn absolute_url(a: &Map<String, Value>, url: &str) -> String {
    if !url.starts_with('/') {
        return url.to_owned();
    }
    let Some(host) = str_attr(a, &["server.address", "net.host.name", "http.host"]) else {
        return url.to_owned();
    };
    let scheme = str_attr(a, &["url.scheme", "http.scheme"]).unwrap_or("http");
    let port = a.get("server.port").or_else(|| a.get("net.host.port")).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
    let default = (scheme == "http" && port == Some(80)) || (scheme == "https" && port == Some(443));
    match port {
        Some(p) if !default && !host.contains(':') => format!("{scheme}://{host}:{p}{url}"),
        _ => format!("{scheme}://{host}{url}"),
    }
}

/// The request headers a server span recorded (`http.request.header.<name>`, opt-in in most
/// instrumentations), as `request.headers` for replay.
fn request_headers(a: &Map<String, Value>) -> Option<Value> {
    let headers: Map<String, Value> = a
        .iter()
        .filter_map(|(k, v)| {
            let name = k.strip_prefix("http.request.header.")?;
            let value = match v {
                Value::Array(items) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                Value::String(s) => s.clone(),
                _ => return None,
            };
            (!name.starts_with("x-glint-")).then(|| (name.to_owned(), Value::String(value)))
        })
        .collect();
    (!headers.is_empty()).then(|| json!({ "headers": headers }))
}

fn str_attr<'a>(m: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| m.get(*k).and_then(Value::as_str)).filter(|s| !s.is_empty())
}

fn as_number(v: &Value) -> Option<Value> {
    match v {
        Value::Number(_) => Some(v.clone()),
        Value::String(s) => s.parse::<f64>().ok().and_then(serde_json::Number::from_f64).map(Value::Number),
        _ => None,
    }
}

/// Attribute values holding JSON as a string (common for messages) become structured.
fn parse_json(v: &Value) -> Value {
    match v {
        Value::String(s) if s.trim_start().starts_with(['[', '{']) => serde_json::from_str(s).unwrap_or_else(|_| v.clone()),
        other => other.clone(),
    }
}

fn put(p: &mut Value, k: &str, v: Option<Value>) {
    if let Some(v) = v.filter(|v| !v.is_null()) {
        p[k] = v;
    }
}

fn duration_ms(s: &Span) -> Value {
    if s.end_ns >= s.start_ns && s.start_ns > 0 {
        json!(((s.end_ns - s.start_ns) as f64 / 1e6 * 1000.0).round() / 1000.0)
    } else {
        Value::Null
    }
}

fn error_level(s: &Span) -> Option<Level> {
    (s.status_code == 2).then_some(Level::Error)
}

fn ts(ns: u64) -> DateTime<Utc> {
    let secs = i64::try_from(ns / 1_000_000_000).unwrap_or(0);
    let nanos = u32::try_from(ns % 1_000_000_000).unwrap_or(0);
    DateTime::from_timestamp(secs, nanos).unwrap_or_default()
}
