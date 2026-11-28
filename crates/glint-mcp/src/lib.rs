//! Glint's MCP server. Transport-agnostic: [`McpServer::handle`] takes one JSON-RPC message
//! (or a batch) and returns the reply; `glint-server` serves it over Streamable HTTP at
//! `/mcp`, and `glint mcp` bridges stdio to that endpoint.
//!
//! Implemented by hand rather than with an SDK crate: the surface Glint needs (initialize,
//! ping, tools) is small and stable, and keeping it here avoids churn from a fast-moving
//! dependency. See `docs/adr/0004-mcp-by-hand.md`.

mod project;
mod tools;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use glint_core::Hub;
use glint_core::agents::{self, Activity};
use serde_json::{Value, json};

pub use project::{line, summary};
pub use tools::Ctx;

/// Protocol revisions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// What the MCP client is told once, at `initialize`: a contract of what Glint sees and what to do
/// in each case, so agents use it for what it does and nothing else. Keep it under 1.5 KB (a test
/// checks) and in step with docs/agents.md ("What Glint sees") and the hook's lines.
pub(crate) const INSTRUCTIONS: &str = "Glint records what programs on this machine did while they ran.\n\
Recorded with no code, in development, after `glint install`: uncaught errors in PHP, Python and \
Node with the stack and the failing frame's values; requests that answered 5xx and failed outgoing \
HTTP calls; SQL; errors logged through Python logging, Laravel's Log or Node's console.error; \
browser errors of a dev page that loads <script src=\"http://127.0.0.1:23600/v1/browser.js\" \
data-project=\"<project>\"></script>; Electron main and windows in development; LLM calls a program reports over OpenTelemetry.\n\
Not seen: errors the app catches and writes only to its own log file; test failures printed as \
text; production builds; processes started without Glint's shim (another machine, a container \
without `glint docker`, NODE_OPTIONS cleared).\n\
What to do:\n\
- A program failed and Glint has it: glint_last_error (stack, values, what ran before); \
glint_problems for what keeps failing; glint_callers when the cause may be in a caller.\n\
- Glint can't see a failure (the app catches it, a test prints it): add temporary glint() calls \
where it matters (the catch block, the error logger, the failing assertion or its inputs), run, \
read them with glint_wait_for or glint_problems, then remove every one and tell the user. Same for \
a value: one temporary glint(value).\n\
- To run a program or Electron app hidden, with Glint for that command only: `glint run --timeout 20 -- npm start`.\n\
Do not: call the tools before anything ran; add Glint to production code; keep a glint() call or \
wire Glint in for good (a logger hook, `glint pipe`) without the user's OK.\n\
Tools read this agent's project; glint_events id=<id> gives one event in full.";

#[derive(Clone)]
pub struct McpServer {
    hub: Hub,
    sessions: Arc<AtomicU64>,
    roots: Arc<Mutex<Roots>>,
}

/// What clients said about their workspace (MCP `roots`), per MCP session.
#[derive(Default)]
struct Roots {
    /// Sessions already asked, so a client that has no roots is asked only once.
    asked: HashSet<String>,
    /// Session id → (project, root folder it came from).
    known: HashMap<String, (String, String)>,
    /// Our `roots/list` request id → (session, who waits for the answer).
    pending: HashMap<String, (String, tokio::sync::oneshot::Sender<()>)>,
}

/// Bounds the per-session maps: sessions are cheap to ask again.
const ROOTS_MAX: usize = 1000;

/// How long a tool call waits for the client to answer `roots/list`.
pub const ROOTS_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Who is calling, as far as the transport knows.
#[derive(Debug, Clone, Default)]
pub struct Caller {
    /// The `Mcp-Session-Id` the client sent back (minted by [`McpServer::handle_from`] at
    /// `initialize`; it carries the client's name, so it survives a glintd restart).
    pub session: Option<String>,
    /// The project the client works in, when the transport knows it (`glint mcp` sends its
    /// working directory's project).
    pub project: Option<String>,
    /// The client's folder, when the transport knows it (`glint mcp` sends its working directory
    /// as `X-Glint-Root`); the fragile map indexes that checkout.
    pub root: Option<String>,
}

/// What a message did besides its reply.
#[derive(Debug, Default)]
pub struct Outcome {
    pub reply: Option<Value>,
    /// The session id to hand back after an `initialize`.
    pub session: Option<String>,
}

impl McpServer {
    pub fn new(hub: Hub) -> Self {
        Self { hub, sessions: Arc::new(AtomicU64::new(0)), roots: Arc::default() }
    }

    /// Whether to ask the client for its workspace roots before answering `msg`: a tool call
    /// from a session whose project nothing has told us yet, asked once per session. The HTTP
    /// transport then answers over SSE: first the [`Self::roots_request`], then the reply.
    pub fn wants_roots(&self, msg: &Value, caller: &Caller) -> bool {
        let Some(session) = caller.session.as_deref() else { return false };
        if caller.project.is_some() || msg.get("method").and_then(Value::as_str) != Some("tools/call") {
            return false;
        }
        if msg["params"]["arguments"]["project"].as_str().is_some_and(|p| !p.is_empty()) {
            return false;
        }
        let r = self.roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        !r.asked.contains(session) && !r.known.contains_key(session)
    }

    /// A `roots/list` request for the client of `session`, and a receiver that fires when its
    /// answer has been handled (by [`Self::handle_from`], from the client's next POST).
    pub fn roots_request(&self, session: &str) -> (Value, tokio::sync::oneshot::Receiver<()>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id = format!("glint-roots-{}", self.sessions.fetch_add(1, Ordering::Relaxed));
        let mut r = self.roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if r.asked.len() >= ROOTS_MAX {
            r.asked.clear();
        }
        if r.pending.len() >= ROOTS_MAX {
            r.pending.clear();
        }
        r.asked.insert(session.to_owned());
        r.pending.insert(id.clone(), (session.to_owned(), tx));
        (json!({ "jsonrpc": "2.0", "id": id, "method": "roots/list" }), rx)
    }

    /// The client answered one of our requests (only `roots/list` so far).
    fn take_response(&self, msg: &Value) {
        let Some(id) = msg.get("id").and_then(Value::as_str) else { return };
        let mut r = self.roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some((session, tx)) = r.pending.remove(id) else { return };
        let roots = msg["result"]["roots"].as_array().cloned().unwrap_or_default();
        let found = roots.iter().filter_map(|x| x["uri"].as_str()).filter_map(root_path).find_map(|dir| {
            let p = glint_core::project::resolve(&dir).map(|r| r.project).or_else(|| glint_core::project::folder_name(&dir))?;
            Some((p, dir))
        });
        if let Some(f) = found {
            if r.known.len() >= ROOTS_MAX {
                r.known.clear();
            }
            r.known.insert(session, f);
        }
        let _ = tx.send(());
    }

    /// The project this caller works in, and how we know.
    fn ctx(&self, caller: &Caller) -> Ctx {
        if let Some(p) = &caller.project {
            return Ctx { project: Some(p.clone()), source: Some("named by the connection".into()), root: caller.root.clone() };
        }
        let r = self.roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match caller.session.as_deref().and_then(|s| r.known.get(s)) {
            Some((p, dir)) => Ctx { project: Some(p.clone()), source: Some(format!("the agent's workspace {dir}")), root: Some(dir.clone()) },
            None => Ctx::default(),
        }
    }

    /// Handles a JSON-RPC request, notification or batch. `None` means nothing to send back
    /// (notifications only).
    pub async fn handle(&self, msg: Value) -> Option<Value> {
        self.handle_from(msg, &Caller::default()).await.reply
    }

    /// Like [`Self::handle`], recording tool calls in the agent activity log (see
    /// `glint_core::agents`).
    pub async fn handle_from(&self, msg: Value, caller: &Caller) -> Outcome {
        match msg {
            Value::Array(items) => {
                let mut out = Vec::new();
                let mut session = None;
                for item in items {
                    let o = Box::pin(self.handle_from(item, caller)).await;
                    session = session.or(o.session);
                    if let Some(r) = o.reply {
                        out.push(r);
                    }
                }
                Outcome { reply: (!out.is_empty()).then_some(Value::Array(out)), session }
            }
            Value::Object(_) => self.one(msg, caller).await,
            _ => Outcome { reply: Some(error(Value::Null, -32600, "invalid request")), session: None },
        }
    }

    async fn one(&self, msg: Value, caller: &Caller) -> Outcome {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        // A client's answer to a request of ours: nothing to reply.
        if method.is_empty() && (msg.get("result").is_some() || msg.get("error").is_some()) {
            self.take_response(&msg);
            return Outcome::default();
        }
        if method == "notifications/roots/list_changed"
            && let Some(s) = &caller.session
        {
            let mut r = self.roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            r.asked.remove(s);
            r.known.remove(s);
        }
        // Notifications (no id) never get a reply, not even an error.
        let Some(id) = id else { return Outcome::default() };
        let mut session = None;
        let result = match method {
            "initialize" => {
                let client = params["clientInfo"]["name"].as_str().unwrap_or("");
                let sid = self.mint_session(client);
                let mut a = Activity::new(client_of(Some(&sid)), agents::MCP_CONNECT);
                a.session = Some(sid.clone());
                a.project.clone_from(&caller.project);
                a.detail = json!({ "version": params["clientInfo"]["version"], "protocol": params["protocolVersion"] });
                self.hub.record_activity(vec![a]).await;
                session = Some(sid);
                Ok(initialize(&params))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools::definitions() })),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let started = Instant::now();
                let ctx = self.ctx(caller);
                let answer = tools::call(&self.hub, name, args.clone(), &ctx).await;
                let mut a = Activity::new(client_of(caller.session.as_deref()), agents::MCP_CALL);
                a.duration_ms = u64::try_from(started.elapsed().as_millis()).ok();
                a.session.clone_from(&caller.session);
                a.project = args["project"].as_str().map(str::to_owned).filter(|p| !p.is_empty()).or_else(|| ctx.project.clone());
                a.tool = Some(name.to_owned());
                let (Ok(text) | Err(text)) = &answer;
                a.result_bytes = Some(text.len() as u64);
                a.is_error = answer.is_err();
                // What the agent saw: the ids in the answer, and the one it asked about. Tools
                // that only write name the event they made, which nobody needed to read.
                let writes_only = matches!(name, "glint_show" | "glint_clear") && args["id"].as_str().is_none();
                if !writes_only {
                    let mut ids = Vec::new();
                    if let Some(i) = args["id"].as_str() {
                        ids.push(i.to_owned());
                    }
                    ids.extend(ids_in(text));
                    a.events = ids;
                }
                self.hub.record_activity(vec![a]).await;
                Ok(match answer {
                    Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
                    Err(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": true }),
                })
            }
            // Some clients probe these even when not advertised; empty is friendlier than an error.
            "resources/list" => Ok(json!({ "resources": [] })),
            "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            other => Err((-32601, format!("method not found: {other}"))),
        };
        let reply = match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, m)) => error(id, code, &m),
        };
        Outcome { reply: Some(reply), session }
    }

    /// `glint-<n>-<client>`: unique per connection and naming the client, so calls made after a
    /// glintd restart (the client keeps its session id) are still attributed.
    fn mint_session(&self, client: &str) -> String {
        let n = self.sessions.fetch_add(1, Ordering::Relaxed);
        let safe: String = client.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')).take(60).collect();
        format!("glint-{:x}{n:x}-{safe}", std::process::id())
    }
}

/// The local folder of a `file://` root URI.
fn root_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    // file:///Users/x or file://localhost/Users/x
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(h) = path.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(h);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    let mut p = String::from_utf8(out).ok()?;
    // file:///C:/x on Windows
    if p.len() > 2 && p.starts_with('/') && p.as_bytes()[2] == b':' {
        p.remove(0);
    }
    (!p.is_empty()).then_some(p)
}

/// The client name a session id carries; `unknown` without one.
fn client_of(session: Option<&str>) -> String {
    session
        .and_then(|s| s.strip_prefix("glint-"))
        .and_then(|s| s.split_once('-'))
        .map(|(_, name)| name)
        .filter(|n| !n.is_empty())
        .unwrap_or("unknown")
        .to_owned()
}

/// Event ids (ULIDs) in a tool's answer, in order, once each.
fn ids_in(text: &str) -> Vec<String> {
    const ULID: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut out: Vec<String> = Vec::new();
    for word in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        if word.len() == 26 && word.bytes().all(|b| ULID.contains(&b)) && word.as_bytes()[0] <= b'7' && !out.iter().any(|o| o == word) {
            out.push(word.to_owned());
            if out.len() == agents::EVENTS_MAX {
                break;
            }
        }
    }
    out
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
    let version = PROTOCOL_VERSIONS.iter().find(|v| **v == asked).copied().unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "glint", "title": "Glint", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

pub fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests;
