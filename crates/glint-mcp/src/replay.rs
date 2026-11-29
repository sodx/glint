//! Replaying a recorded request: `POST /v1/replay`, `glint_runs action=replay|curl` and the
//! window's "Copy as curl" and "Replay" share this module. Safety rules (PROTOCOL.md §7.3):
//!
//! - only loopback targets (`localhost`, `*.localhost`, `127.0.0.0/8`, `::1`, `0.0.0.0`,
//!   `host.docker.internal`), checked on the recorded URL with no DNS lookup;
//! - values glintd redacted are never sent as `[redacted]`: each becomes a named placeholder the
//!   caller fills in (`fill`), and a replay with an unfilled one is refused;
//! - methods other than GET, HEAD and OPTIONS need `confirm`, so the window and agents ask first;
//! - a request recorded on another machine (an event glintd marked `glint_via: "remote"`: a
//!   container, a phone) is never sent: its loopback URL meant that machine, not this one, and
//!   anyone there could aim it at a service here. Its curl is still printed;
//! - the replay is a new run (`X-Glint-Run`) that names the original (`X-Glint-Replay-Of`), and
//!   glintd records the answer it got in that run.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use glint_core::{Hub, Query};
use glint_protocol::{Envelope, IncomingEnvelope, Level, Meta};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MARKER: &str = "[redacted]";
/// Headers never replayed as recorded: the transport sets them again.
const HOP: &[&str] = &[
    "host",
    "content-length",
    "connection",
    "keep-alive",
    "transfer-encoding",
    "te",
    "upgrade",
    "accept-encoding",
    "proxy-connection",
    "proxy-authorization",
];
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
const ANSWER_MAX: usize = 1 << 20;
const PREVIEW_CHARS: usize = 2000;

/// One piece of a recorded string: text as recorded, or a value glintd redacted.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Part {
    Text(String),
    Secret { secret: String },
}

/// A recorded string with its redacted spots cut out as named placeholders.
pub type Parts = Vec<Part>;

/// The request a run recorded, ready to be printed (curl, tests) or sent again.
#[derive(Debug, Clone, Serialize)]
pub struct Recorded {
    pub run: String,
    pub project: String,
    /// The event it was read from (the request's root `core.measure`).
    pub event: String,
    pub label: Option<String>,
    pub method: String,
    pub url: Parts,
    pub headers: Vec<(String, Parts)>,
    /// `None` when there was no body; base64 bodies are kept as is (no placeholders inside).
    pub body: Option<Parts>,
    pub body_base64: bool,
    /// Why the body is missing or cut: "multipart", "cut at 65536 of 120000 bytes", ...
    pub body_note: Option<String>,
    pub route: Option<String>,
    pub status: Option<u64>,
    /// The placeholders, each once, in order: name and where it is.
    pub secrets: Vec<(String, String)>,
    /// Python, PHP or JavaScript, from the SDK that recorded it.
    pub lang: Option<String>,
    pub file: Option<String>,
    /// Recorded on another machine (`meta.glint_via = "remote"`): curl only, never replayed.
    #[serde(skip)]
    pub remote: bool,
}

impl Recorded {
    pub fn path(&self) -> String {
        let url = plain(&self.url, MARKER);
        match url.find("://") {
            Some(i) => url[i + 3..].find('/').map_or_else(|| "/".to_owned(), |j| url[i + 3 + j..].to_owned()),
            None => url,
        }
    }

    pub fn header(&self, name: &str) -> Option<&Parts> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v)
    }

    /// Headers worth putting in a test or curl: not hop-by-hop, not what the client adds anyway.
    pub fn kept_headers(&self) -> impl Iterator<Item = &(String, Parts)> {
        const NOISE: &[&str] = &["user-agent", "accept", "accept-language", "cache-control", "pragma", "origin", "referer", "dnt", "priority"];
        self.headers.iter().filter(|(k, _)| {
            let k = k.to_ascii_lowercase();
            !HOP.contains(&k.as_str()) && !NOISE.contains(&k.as_str()) && !k.starts_with("sec-") && !k.starts_with("x-glint-")
        })
    }

    pub fn is_safe_method(&self) -> bool {
        matches!(self.method.as_str(), "GET" | "HEAD" | "OPTIONS")
    }
}

/// Text with every placeholder written by `secret`.
pub fn render(parts: &Parts, secret: impl Fn(&str) -> String) -> String {
    parts
        .iter()
        .map(|p| match p {
            Part::Text(t) => t.clone(),
            Part::Secret { secret: s } => secret(s),
        })
        .collect()
}

/// Text with placeholders written as `fill` (for display only).
pub fn plain(parts: &Parts, fill: &str) -> String {
    render(parts, |_| fill.to_owned())
}

/// `AUTHORIZATION` for `Authorization`, `X_API_KEY` for `x-api-key`.
fn env_name(s: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            if c.is_ascii_uppercase() && prev_lower {
                out.push('_');
            }
            out.push(c.to_ascii_uppercase());
            prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        } else {
            if !out.ends_with('_') && !out.is_empty() {
                out.push('_');
            }
            prev_lower = false;
        }
    }
    let out = out.trim_matches('_').to_owned();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) { format!("SECRET_{out}") } else { out }
}

/// Characters that end a secret token when looking back from a `…[redacted]` marker.
fn delimits(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '&' | '=' | ':' | ',' | ';' | '(' | ')' | '{' | '}' | '[' | ']' | '<' | '>' | '/' | '?' | '@')
}

/// The key a secret in text belongs to: `password` in `"password": "[redacted]"` or
/// `password=[redacted]`.
fn key_before(text: &str) -> Option<String> {
    let t = text.trim_end_matches(['"', '\'', ' ', '\t']);
    let t = t.strip_suffix([':', '='])?;
    let t = t.trim_end_matches(['"', '\'', ' ', '\t']);
    let key: String = t.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')).collect::<Vec<_>>().into_iter().rev().collect();
    (!key.is_empty()).then_some(key)
}

/// Splits `text` at glintd's redaction markers. `name` names a secret with no key of its own.
fn split(text: &str, name: &str, names: &mut Names) -> Parts {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(MARKER) {
        let mut start = i;
        // `sk-ant-…[redacted]`: the prefix glintd kept belongs to the secret.
        if rest[..i].ends_with('…') {
            start = i - '…'.len_utf8();
            while let Some(c) = rest[..start].chars().next_back() {
                if delimits(c) {
                    break;
                }
                start -= c.len_utf8();
            }
        }
        let before = &rest[..start];
        let key = key_before(before).map(|k| env_name(&k)).unwrap_or_else(|| name.to_owned());
        if !before.is_empty() {
            out.push(Part::Text(before.to_owned()));
        }
        out.push(Part::Secret { secret: names.take(&key) });
        rest = &rest[i + MARKER.len()..];
    }
    if !rest.is_empty() || out.is_empty() {
        out.push(Part::Text(rest.to_owned()));
    }
    out
}

/// Placeholder names, each used once per request.
#[derive(Default)]
struct Names {
    used: BTreeMap<String, usize>,
}

impl Names {
    fn take(&mut self, base: &str) -> String {
        let n = self.used.entry(base.to_owned()).or_insert(0);
        *n += 1;
        if *n == 1 { base.to_owned() } else { format!("{base}_{n}") }
    }
}

/// The request recorded in `e`, when it has one: a root `core.measure` (or a WordPress request
/// log) with a method and an absolute URL.
pub fn from_event(e: &Envelope) -> Option<Recorded> {
    let p = &e.payload;
    let method = p.get("method").and_then(Value::as_str)?.to_ascii_uppercase();
    let url = p.get("url").and_then(Value::as_str).filter(|u| u.contains("://"))?;
    let req = p.get("request").cloned().unwrap_or(Value::Null);
    let mut names = Names::default();
    let url = split(url, "URL_SECRET", &mut names);
    let mut headers = Vec::new();
    if let Some(h) = req.get("headers").and_then(Value::as_object) {
        for (k, v) in h {
            let text = match v {
                Value::String(s) => s.clone(),
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                Value::Null => continue,
                other => other.to_string(),
            };
            // A whole value redacted under its header name is named after the header.
            headers.push((k.clone(), split(&text, &env_name(k), &mut names)));
        }
    }
    let base64 = req.get("body_encoding").and_then(Value::as_str) == Some("base64");
    let body = req.get("body").and_then(Value::as_str).map(|b| if base64 { vec![Part::Text(b.to_owned())] } else { split(b, "BODY_SECRET", &mut names) });
    let mut note = req.get("body_skipped").and_then(Value::as_str).map(str::to_owned);
    if req.get("body_truncated").and_then(Value::as_bool) == Some(true) {
        let total = req.get("body_bytes").and_then(Value::as_u64).map(|n| format!(" of {n}")).unwrap_or_default();
        note = Some(format!("cut at 65536{total} bytes"));
    }
    let mut secrets = Vec::new();
    let seen = |parts: &Parts, at: &str, secrets: &mut Vec<(String, String)>| {
        for p in parts {
            if let Part::Secret { secret } = p
                && !secrets.iter().any(|(n, _)| n == secret)
            {
                secrets.push((secret.clone(), at.to_owned()));
            }
        }
    };
    seen(&url, "URL", &mut secrets);
    for (k, v) in &headers {
        seen(v, &format!("header {k}"), &mut secrets);
    }
    if let Some(b) = &body {
        seen(b, "body", &mut secrets);
    }
    Some(Recorded {
        run: e.run.clone(),
        project: e.project.clone(),
        event: e.id.clone(),
        label: e.meta.label.clone(),
        method,
        url,
        headers,
        body,
        body_base64: base64,
        body_note: note,
        route: p.get("route").and_then(Value::as_str).map(str::to_owned),
        status: p.get("status").and_then(Value::as_u64),
        secrets,
        lang: e.origin.lang.clone(),
        file: e.origin.file.clone(),
        remote: e.meta.extra.get("glint_via").and_then(Value::as_str) == Some("remote"),
    })
}

/// The request recorded in `run` (of `project`, when given).
pub async fn find(hub: &Hub, run: &str, project: Option<String>) -> Result<Recorded, String> {
    let q = Query { run: Some(run.to_owned()), project, limit: Some(500), ..Query::default() };
    let events = hub.query(q).await.map_err(|e| format!("Glint store error: {e}"))?;
    if events.is_empty() {
        return Err(format!("No run named {run}."));
    }
    // The root is sent last; prefer events with no parent.
    events
        .iter()
        .rev()
        .filter(|e| e.parent.is_none())
        .chain(events.iter().rev())
        .find_map(from_event)
        .ok_or_else(|| format!("Run {run} recorded no request to replay: only web requests (Laravel, Django, Flask, FastAPI, Express, Next.js, node:http, WordPress, OpenTelemetry server spans) can be replayed."))
}

// ------------------------------------------------------------------ curl

/// Single-quoted for a POSIX shell.
fn sq(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Parts as one shell word: text single-quoted, placeholders as `${NAME:?…}`, which stops the
/// command with that message while the variable is unset.
fn shell_word(parts: &Parts) -> String {
    let mut out = String::new();
    for p in merged(parts) {
        match p {
            Part::Text(t) if !t.is_empty() => out.push_str(&sq(&t)),
            Part::Text(_) => {}
            Part::Secret { secret } => out.push_str(&format!("\"${{{secret}:?redacted by Glint, set {secret}}}\"")),
        }
    }
    if out.is_empty() { "''".to_owned() } else { out }
}

/// Neighbouring text parts as one.
fn merged(parts: &Parts) -> Parts {
    let mut out: Parts = Vec::new();
    for p in parts {
        match (out.last_mut(), p) {
            (Some(Part::Text(a)), Part::Text(b)) => a.push_str(b),
            _ => out.push(p.clone()),
        }
    }
    out
}

/// The recorded request as a curl command. Redacted values are shell variables to set first.
pub fn curl(r: &Recorded) -> String {
    let mut lines = vec![format!("# Glint run {} ({}{})", r.run, r.method, r.status.map(|s| format!(" → {s}")).unwrap_or_default())];
    if !r.secrets.is_empty() {
        let names: Vec<&str> = r.secrets.iter().map(|(n, _)| n.as_str()).collect();
        lines.push(format!("# Glint redacted {}: export {} first", names.join(", "), names.iter().map(|n| format!("{n}=…")).collect::<Vec<_>>().join(" ")));
    }
    if let Some(n) = &r.body_note {
        lines.push(format!("# body not complete: {n}"));
    }
    let mut cmd = vec![format!("curl -i -X {} {}", r.method, shell_word(&r.url))];
    for (k, v) in r.headers.iter().filter(|(k, _)| !HOP.contains(&k.to_ascii_lowercase().as_str()) && !k.to_ascii_lowercase().starts_with("x-glint-")) {
        let mut parts = vec![Part::Text(format!("{k}: "))];
        parts.extend(v.iter().cloned());
        cmd.push(format!("  -H {}", shell_word(&parts)));
    }
    if let Some(b) = &r.body {
        if r.body_base64 {
            lines.push(format!("# binary body: echo {} | base64 -d > body.bin", sq(&plain(b, ""))));
            cmd.push("  --data-binary @body.bin".to_owned());
        } else {
            cmd.push(format!("  --data-raw {}", shell_word(b)));
        }
    }
    lines.push(cmd.join(" \\\n"));
    lines.join("\n")
}

// ------------------------------------------------------------------ the loopback rule

/// Where a replay may go: the recorded URL's host, only when it is this machine. No DNS lookup,
/// so a name that resolves elsewhere is refused by its spelling.
#[derive(Debug, PartialEq)]
pub struct Target {
    pub addr: SocketAddr,
    /// `host[:port]` as recorded, for the Host header.
    pub authority: String,
    pub path: String,
}

pub fn target(url: &str) -> Result<Target, String> {
    let (scheme, rest) = url.split_once("://").ok_or("the recorded URL has no scheme")?;
    if !scheme.eq_ignore_ascii_case("http") {
        return Err(format!("only http:// requests are replayed ({scheme}:// is not); use Copy as curl instead"));
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let mut path = rest[end..].split('#').next().unwrap_or("").to_owned();
    if path.is_empty() || path.starts_with('?') {
        path.insert(0, '/');
    }
    if authority.contains('@') {
        return Err("the recorded URL carries credentials; replay refuses it".into());
    }
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6.split_once(']').ok_or("bad IPv6 address")?;
        (h.to_owned(), after.strip_prefix(':').map(str::to_owned))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_owned(), Some(p.to_owned())),
            None => (authority.to_owned(), None),
        }
    };
    let port: u16 = match port.filter(|p| !p.is_empty()) {
        Some(p) => p.parse().map_err(|_| format!("bad port in {authority}"))?,
        None => 80,
    };
    let h = host.to_ascii_lowercase();
    let ip: IpAddr = if h == "localhost" || h.ends_with(".localhost") || h == "host.docker.internal" || h == "0.0.0.0" {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        match h.parse::<IpAddr>() {
            Ok(ip) if ip.is_loopback() => ip,
            _ => return Err(format!("{host} is not this machine: Glint replays requests only to localhost, 127.0.0.1, ::1 or host.docker.internal")),
        }
    };
    Ok(Target { addr: SocketAddr::new(ip, port), authority: authority.to_owned(), path })
}

// ------------------------------------------------------------------ sending

/// What a replay asks for besides the run.
#[derive(Debug, Default, Clone, serde::Deserialize)]
pub struct Options {
    /// Values for the placeholders, by name.
    #[serde(default)]
    pub fill: BTreeMap<String, String>,
    /// Required for methods other than GET, HEAD and OPTIONS.
    #[serde(default)]
    pub confirm: bool,
}

/// Why a replay did not go out, for the caller to act on.
#[derive(Debug, Serialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum Refusal {
    /// Placeholders without a value in `fill`.
    NeedsValues { message: String, fill: Vec<Fill> },
    /// A method that may change data: ask, then send `confirm: true`.
    NeedsConfirm { message: String, method: String },
    Refused { message: String },
}

impl Refusal {
    pub fn message(&self) -> &str {
        match self {
            Refusal::NeedsValues { message, .. } | Refusal::NeedsConfirm { message, .. } | Refusal::Refused { message } => message,
        }
    }
}

/// A placeholder to fill in: its name and where it is (`header Authorization`, `body`, `URL`).
#[derive(Debug, Serialize)]
pub struct Fill {
    pub name: String,
    pub at: String,
}

/// The answer a replay got.
#[derive(Debug, Serialize)]
pub struct Replayed {
    /// The new run (the app's SDK records the request in it too).
    pub run: String,
    pub replay_of: String,
    pub status: u16,
    pub duration_ms: f64,
    pub content_type: Option<String>,
    pub body: String,
    pub body_truncated: bool,
    /// The event glintd recorded in the new run.
    pub event: String,
}

/// Checks the rules, sends the request again and records the answer in a new run.
pub async fn replay(hub: &Hub, r: &Recorded, o: &Options) -> Result<Replayed, Refusal> {
    let refused = |m: String| Refusal::Refused { message: m };
    if r.remote {
        return Err(refused(format!(
            "run {} was recorded on another machine (a container or a phone): its URL meant that machine, so Glint does not send it from here. Copy it as curl and run it where the app runs",
            r.run
        )));
    }
    let missing: Vec<(String, String)> = r.secrets.iter().filter(|(n, _)| o.fill.get(n).is_none_or(|v| v.is_empty())).cloned().collect();
    if !missing.is_empty() {
        return Err(Refusal::NeedsValues {
            message: format!(
                "Glint redacted {} in run {}; pass the real values in fill (they are sent to the app only, never stored)",
                missing.iter().map(|(n, at)| format!("{n} ({at})")).collect::<Vec<_>>().join(", "),
                r.run
            ),
            fill: missing.into_iter().map(|(name, at)| Fill { name, at }).collect(),
        });
    }
    let fill = |n: &str| o.fill.get(n).cloned().unwrap_or_default();
    let url = render(&r.url, fill);
    let t = target(&url).map_err(refused)?;
    if !r.is_safe_method() && !o.confirm {
        return Err(Refusal::NeedsConfirm {
            message: format!("{} may change data in the app: ask the user, then replay with confirm=true", r.method),
            method: r.method.clone(),
        });
    }
    let body: Vec<u8> = match &r.body {
        Some(b) if r.body_base64 => b64_decode(&plain(b, "")).ok_or_else(|| refused("the recorded body is not valid base64".into()))?,
        Some(b) => render(b, fill).into_bytes(),
        None => Vec::new(),
    };
    let new_run = format!("replay-{}", ulid::Ulid::new());
    let mut head = format!("{} {} HTTP/1.1\r\nHost: {}\r\n", r.method, t.path, t.authority);
    for (k, v) in &r.headers {
        let low = k.to_ascii_lowercase();
        if HOP.contains(&low.as_str()) || low.starts_with("x-glint-") {
            continue;
        }
        let value = render(v, fill);
        if k.contains(['\r', '\n', ':']) || value.contains(['\r', '\n']) {
            return Err(refused(format!("header {k} has a line break; replay refuses it")));
        }
        head.push_str(&format!("{k}: {value}\r\n"));
    }
    head.push_str(&format!("X-Glint-Run: {new_run}\r\nX-Glint-Replay-Of: {}\r\nConnection: close\r\n", r.run));
    if !body.is_empty() || !r.is_safe_method() {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    let t0 = Instant::now();
    let answer = send(t.addr, head.into_bytes(), body).await.map_err(|e| refused(format!("could not reach {}: {e}", t.authority)))?;
    let duration_ms = (t0.elapsed().as_secs_f64() * 10_000.0).round() / 10.0;
    let (status, content_type, body_bytes) = parse_answer(&answer).ok_or_else(|| refused(format!("{} did not answer HTTP", t.authority)))?;
    let text = String::from_utf8_lossy(&body_bytes);
    let truncated = text.chars().count() > PREVIEW_CHARS;
    let preview: String = text.chars().take(PREVIEW_CHARS).collect();
    let e = IncomingEnvelope {
        v: None,
        id: None,
        ts: None,
        run: Some(new_run.clone()),
        parent: None,
        project: Some(r.project.clone()),
        origin: glint_protocol::Origin { sdk: Some(format!("glintd-replay/{}", env!("CARGO_PKG_VERSION"))), ..Default::default() },
        kind: "core.log".into(),
        payload: json!({
            "message": format!("Replay of {} {} → {status} in {duration_ms} ms", r.method, r.path()),
            "replay_of": r.run,
            "method": r.method,
            "url": plain(&r.url, MARKER),
            "status": status,
            "duration_ms": duration_ms,
            "response": { "content_type": content_type, "body": preview, "body_truncated": truncated },
        }),
        // Info even for a 5xx: the app's own events in this run carry the failure, and the replay
        // itself is not a new problem.
        meta: Meta { label: Some("replay".into()), level: Some(Level::Info), ..Meta::default() },
    };
    let events = hub.normalise(vec![e]);
    let event = events[0].id.clone();
    hub.submit(events).await.map_err(|e| refused(format!("could not record the replay: {e}")))?;
    Ok(Replayed { run: new_run, replay_of: r.run.clone(), status, duration_ms, content_type, body: preview, body_truncated: truncated, event })
}

/// Earlier replays of `run`: (new run, status, when, event id), newest first.
pub async fn replays_of(hub: &Hub, run: &str, project: Option<String>) -> Vec<Value> {
    let q = Query { project, kind: Some("core.log".into()), q: Some(run.to_owned()), limit: Some(20), ..Query::default() };
    let Ok(events) = hub.query(q).await else { return Vec::new() };
    events
        .iter()
        .rev()
        .filter(|e| e.meta.label.as_deref() == Some("replay") && e.payload.get("replay_of").and_then(Value::as_str) == Some(run))
        .map(|e| json!({ "run": e.run, "status": e.payload.get("status"), "duration_ms": e.payload.get("duration_ms"), "ts": e.ts, "id": e.id }))
        .collect()
}

async fn send(addr: SocketAddr, head: Vec<u8>, body: Vec<u8>) -> std::io::Result<Vec<u8>> {
    let timeout = |what: &str| std::io::Error::new(std::io::ErrorKind::TimedOut, format!("{what} timed out"));
    let mut s = tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(addr)).await.map_err(|_| timeout("connecting"))??;
    let io = async {
        s.write_all(&head).await?;
        s.write_all(&body).await?;
        let mut out = Vec::new();
        let mut buf = [0u8; 16384];
        loop {
            let n = s.read(&mut buf).await?;
            if n == 0 || out.len() >= ANSWER_MAX {
                break;
            }
            out.extend_from_slice(&buf[..n]);
            if answer_complete(&out) {
                break;
            }
        }
        Ok::<_, std::io::Error>(out)
    };
    tokio::time::timeout(ANSWER_TIMEOUT, io).await.map_err(|_| timeout("waiting for the answer"))?
}

/// True once a Content-Length body is all in (servers may keep the connection open anyway).
fn answer_complete(buf: &[u8]) -> bool {
    let Some(end) = find_bytes(buf, b"\r\n\r\n") else { return false };
    let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
    if let Some(len) = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()) {
        return buf.len() >= end + 4 + len;
    }
    head.contains("transfer-encoding: chunked") && buf.ends_with(b"0\r\n\r\n")
}

fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Status, content type and body (chunked encoding undone) of an HTTP/1.x answer.
fn parse_answer(buf: &[u8]) -> Option<(u16, Option<String>, Vec<u8>)> {
    let end = find_bytes(buf, b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&buf[..end]);
    let mut lines = head.lines();
    let status: u16 = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let mut content_type = None;
    let mut chunked = false;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            if k == "content-type" {
                content_type = Some(v.trim().to_owned());
            } else if k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
        }
    }
    let mut body = buf[end + 4..].to_vec();
    if chunked {
        let mut out = Vec::new();
        let mut rest = &body[..];
        while let Some(i) = find_bytes(rest, b"\r\n") {
            let size = usize::from_str_radix(String::from_utf8_lossy(&rest[..i]).split(';').next()?.trim(), 16).ok()?;
            if size == 0 {
                break;
            }
            let from = i + 2;
            let to = (from + size).min(rest.len());
            out.extend_from_slice(&rest[from..to]);
            rest = rest.get(to + 2..).unwrap_or(&[]);
        }
        body = out;
    }
    Some((status, content_type, body))
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(payload: Value) -> Recorded {
        let e: Envelope = serde_json::from_value(json!({
            "v": 1, "id": "e1", "ts": "2026-11-29T10:00:00Z", "run": "python-01", "project": "shop", "kind": "core.measure",
            "origin": {"lang": "python"}, "payload": payload
        }))
        .unwrap();
        from_event(&e).unwrap()
    }

    #[test]
    fn redacted_values_become_named_placeholders() {
        let r = rec(json!({"method": "POST", "url": "http://127.0.0.1:5000/login?token=[redacted]", "status": 500, "request": {
            "headers": {"Authorization": "[redacted]", "Content-Type": "application/json", "X-Api-Key": "sk-ant-…[redacted]"},
            "body": "{\"user\": \"ann\", \"password\": \"[redacted]\"}"
        }}));
        let names: Vec<&str> = r.secrets.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["TOKEN", "AUTHORIZATION", "X_API_KEY", "PASSWORD"]);
        let c = curl(&r);
        assert!(!c.contains(MARKER), "{c}");
        assert!(!c.contains("sk-ant-"), "{c}");
        assert!(c.contains(r#"-H 'Authorization: '"${AUTHORIZATION:?redacted by Glint, set AUTHORIZATION}""#), "{c}");
        assert!(c.contains(r#"--data-raw '{"user": "ann", "password": "'"${PASSWORD:?redacted by Glint, set PASSWORD}"'"}'"#), "{c}");
        assert!(c.contains("export TOKEN=… AUTHORIZATION=… X_API_KEY=… PASSWORD=… first"), "{c}");
    }

    #[test]
    fn the_same_key_twice_gets_two_names() {
        let r = rec(json!({"method": "POST", "url": "http://localhost/x", "request": {"headers": {}, "body": "password=[redacted]&password=[redacted]"}}));
        assert_eq!(r.secrets.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["PASSWORD", "PASSWORD_2"]);
    }

    #[test]
    fn curl_runs_in_a_shell_and_stops_on_an_unset_secret() {
        let r = rec(json!({"method": "POST", "url": "http://127.0.0.1:1/it's", "request": {"headers": {"Authorization": "[redacted]"}, "body": "a='b'"}}));
        let c = curl(&r).replace("curl -i", "printf '%s\\n'");
        let ok = std::process::Command::new("sh").arg("-c").arg(&c).env("AUTHORIZATION", "Bearer real").output().unwrap();
        let out = String::from_utf8_lossy(&ok.stdout);
        assert!(out.contains("Authorization: Bearer real") && out.contains("a='b'") && out.contains("it's"), "{out}");
        let unset = std::process::Command::new("sh").arg("-c").arg(&c).env_remove("AUTHORIZATION").output().unwrap();
        assert!(!unset.status.success());
        assert!(String::from_utf8_lossy(&unset.stderr).contains("redacted by Glint"));
    }

    #[test]
    fn only_this_machine_is_a_target() {
        for ok in ["http://localhost:3000/a", "http://127.0.0.1/a?b", "http://[::1]:8080/", "http://api.localhost:5173", "http://host.docker.internal:8000/x", "http://127.9.9.9:1/", "http://0.0.0.0:8000/"] {
            assert!(target(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://example.com/",
            "http://10.0.0.5:3000/",
            "http://192.168.1.2/",
            "http://localhost.example.com/",
            "http://127.0.0.1.nip.io/",
            "https://localhost/",
            "http://user:pw@localhost/",
            "http://[::ffff:8.8.8.8]/",
            "ftp://localhost/",
        ] {
            assert!(target(bad).is_err(), "{bad}");
        }
        let t = target("http://host.docker.internal:8000/x?y=1#f").unwrap();
        assert_eq!((t.addr.to_string().as_str(), t.authority.as_str(), t.path.as_str()), ("127.0.0.1:8000", "host.docker.internal:8000", "/x?y=1"));
        assert_eq!(target("http://localhost:3000?q").unwrap().path, "/?q");
    }

    #[test]
    fn answers_are_parsed() {
        let (s, ct, b) = parse_answer(b"HTTP/1.1 500 Internal\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n").unwrap();
        assert_eq!((s, ct.as_deref(), b.as_slice()), (500, Some("text/plain"), b"hello world".as_slice()));
        assert!(answer_complete(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));
        assert!(!answer_complete(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nok"));
        assert_eq!(b64_decode("aGk/Pw==").unwrap(), b"hi??");
    }

    #[test]
    fn names() {
        assert_eq!(env_name("Authorization"), "AUTHORIZATION");
        assert_eq!(env_name("x-api-key"), "X_API_KEY");
        assert_eq!(env_name("apiKey"), "API_KEY");
        assert_eq!(env_name("2fa"), "SECRET_2FA");
    }
}
