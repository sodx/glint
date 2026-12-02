use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Query as QueryParams, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use glint_core::control::ResolveError;
use glint_core::{Hub, PauseState, Query, Resolution, ResumeError, SubmitError};
use glint_ingest::native;
use glint_protocol::{MAX_BODY_BYTES, PROTOCOL_VERSION};
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

/// Kinds the bundled UI renders specially. Everything else renders as a JSON tree.
const KNOWN_KINDS: &[&str] = &[
    "core.value",
    "core.log",
    "core.text",
    "core.json",
    "core.html",
    "core.markdown",
    "core.mermaid",
    "core.table",
    "core.exception",
    "core.trace",
    "core.measure",
    "core.separator",
    "core.screen",
    "core.clear",
    "core.update",
    "ctl.pause",
    "agent.session",
    "agent.step",
    "agent.tool_call",
    "agent.tool_result",
    "agent.permission",
    "llm.call",
    "core.span",
    "ctl.resume",
    "sql.query",
];

#[derive(Clone)]
pub struct AppState {
    pub hub: Hub,
    pub mcp: glint_mcp::McpServer,
    pub stop: watch::Receiver<bool>,
    /// Adapters this daemon runs, for `/v1/info`.
    pub adapters: std::sync::Arc<Vec<String>>,
    pub admin: Option<std::sync::Arc<dyn crate::Admin>>,
    /// This router serves a listener for other machines (`Options::remote`).
    pub remote: bool,
}

impl axum::extract::FromRef<AppState> for Hub {
    fn from_ref(s: &AppState) -> Hub {
        s.hub.clone()
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        // The design gallery: the same page, which draws every component in every state.
        .route("/gallery", get(index))
        .route("/v1/info", get(info))
        .route("/v1/events", post(ingest).get(list))
        .route("/v1/runs", get(runs))
        .route("/v1/runs/diff", get(run_diff))
        .route("/v1/findings", get(findings))
        .route("/v1/projects", get(projects))
        .route("/v1/projects/{name}", post(project_prefs))
        .route("/v1/projects/{name}/clear", post(project_clear))
        .route("/v1/project/defaults", get(crate::defaults::defaults))
        .route("/v1/problems", get(problems))
        .route("/v1/tests", get(test_runs))
        .route("/v1/replay", get(replay_get).post(replay_post))
        .route("/v1/testgen", get(testgen))
        .route("/v1/events/{id}", get(one))
        .route("/v1/evals", get(eval_datasets))
        .route("/v1/evals/{dataset}", get(eval_cases).post(eval_add).delete(eval_remove))
        .route("/v1/stream", get(stream))
        .route("/v1/hooks/{agent}", post(hook))
        .route("/v1/browser.js", get(browser_js))
        .route("/v1/expect", post(expect))
        .route("/v1/settings", get(settings_get).put(settings_put))
        .route("/v1/devices", get(devices_get).post(devices_post))
        .route("/v1/setup", get(crate::setup::status).post(crate::setup::install))
        .route("/v1/report", post(crate::setup::report))
        .route("/v1/extension", get(crate::setup::extension_status))
        .route("/v1/extension/reveal", post(crate::setup::extension_reveal))
        .route("/v1/data/prune", post(data_prune))
        .route("/v1/data/clear", post(data_clear))
        .route("/v1/source", get(crate::source::source))
        .route("/v1/open", post(crate::source::open))
        .route("/v1/editors", get(crate::source::editors))
        .route("/v1/fragile", get(fragile))
        .route("/v1/codemap", get(codemap))
        .route("/v1/graph", get(code_graph))
        .route("/v1/graph/failure", get(failure_code))
        .route("/v1/failures/file", get(crate::file_failures::file_failures))
        .route("/v1/agents/stats", get(agent_stats))
        .route("/v1/agents/reads", get(agent_reads))
        .route("/v1/agents/sessions", get(agent_sessions))
        .route("/v1/agents/activity", post(agent_activity))
        .route("/v1/ctl", get(pauses))
        .route("/v1/ctl/{id}", get(wait_pause))
        .route("/v1/ctl/{id}/resume", post(resume))
        .route("/mcp", post(mcp).get(|| async { StatusCode::METHOD_NOT_ALLOWED }).delete(|| async { StatusCode::NO_CONTENT }))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
}

/// `POST /v1/expect`: wait for expectations over events (see glint_core::expect) and report.
/// `{expect: [...], ordered?, no_errors?, project?, run?, after?, lookback_s?, timeout_s?}` →
/// `{pass, steps, failure?, events_seen, report}`.
async fn expect(State(hub): State<Hub>, Json(r): Json<glint_core::expect::Request>) -> Response {
    let x = match r.expectation() {
        Ok(x) => x,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match glint_core::expect::run(&hub, x, r.scope).await {
        Ok(v) => {
            let mut body = serde_json::to_value(&v).unwrap_or_default();
            body["report"] = json!(v.report());
            Json(body).into_response()
        }
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// `GET /v1/fragile?project=&root=&path=&limit=&cached=`: the fragile code map
/// (`glint-index`, docs/design/fragile-map.md), with `text` the same projection agents read.
async fn fragile(State(hub): State<Hub>, QueryParams(r): QueryParams<glint_index::Request>) -> Response {
    match glint_index::report(&hub, &r).await {
        Ok(rep) => {
            let text = glint_index::text::render(&rep, r.path.as_deref());
            let mut body = serde_json::to_value(&rep).unwrap_or_default();
            body["text"] = json!(text);
            Json(body).into_response()
        }
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

/// `GET /v1/codemap?project=&root=&path=&cached=`: every source file of the project's checkout as
/// a tree, the fragile ones highlighted (same evidence as `/v1/fragile`), with the agents' `text`.
async fn codemap(State(hub): State<Hub>, QueryParams(r): QueryParams<glint_index::Request>) -> Response {
    match glint_index::map::code_map(&hub, &r).await {
        Ok(m) => {
            let text = glint_index::map::render(&m, r.path.as_deref());
            let mut body = serde_json::to_value(&m).unwrap_or_default();
            body["text"] = json!(text);
            Json(body).into_response()
        }
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

/// `GET /v1/graph?project=&root=&file=&symbol=&depth=`: a file's imports, dependents and
/// functions with their callers and callees, or a symbol's callers and callees `depth` hops out,
/// each with the runtime failures seen there; `text` is what `glint_callers` returns.
async fn code_graph(State(hub): State<Hub>, QueryParams(r): QueryParams<glint_index::nav::GraphRequest>) -> Response {
    match glint_index::nav::graph(&hub, &r).await {
        Ok(a) => {
            let text = glint_index::nav::render(&a);
            let mut body = serde_json::to_value(&a).unwrap_or_default();
            body["text"] = json!(text);
            Json(body).into_response()
        }
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(serde::Deserialize)]
struct FailureCodeQuery {
    id: String,
    root: Option<String>,
    /// How long to wait for a first index of the checkout, at most 2000 ms (default 300).
    wait_ms: Option<u64>,
}

/// `GET /v1/graph/failure?id=&root=&wait_ms=`: one or two lines from the code index about the
/// failure `id`: who calls the function that threw, and what they pass for a parameter the
/// failing line uses (`glint_index::at`). `{lines, pending}`; what `glint hook` appends to its
/// failure report.
async fn failure_code(State(hub): State<Hub>, QueryParams(q): QueryParams<FailureCodeQuery>) -> Response {
    let e = match hub.get(q.id.clone()).await {
        Ok(Some(e)) => e,
        Ok(None) => return error(StatusCode::NOT_FOUND, format!("no event {}", q.id)),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let wait = std::time::Duration::from_millis(q.wait_ms.unwrap_or(300).min(2000));
    Json(glint_index::at::at_failure(&e, q.root.as_deref(), wait).await).into_response()
}

// ---- settings and data (the Settings page)

fn no_admin() -> Response {
    error(StatusCode::NOT_FOUND, "settings are not available here".into())
}

async fn settings_get(State(s): State<AppState>) -> Response {
    match &s.admin {
        Some(a) => Json(a.settings()).into_response(),
        None => no_admin(),
    }
}

/// The phones listener (`devices.rs`): its state, with the token, for programs on this machine.
async fn devices_get() -> Json<crate::devices::Status> {
    Json(crate::devices::status())
}

#[derive(serde::Deserialize)]
struct DevicesChange {
    enabled: bool,
    port: Option<u16>,
}

/// `{"enabled": true, "port": 23601}` starts it with a new token; `{"enabled": false}` stops it.
async fn devices_post(State(s): State<AppState>, Json(c): Json<DevicesChange>) -> Response {
    if !c.enabled {
        crate::devices::disable();
        return Json(crate::devices::status()).into_response();
    }
    match crate::devices::enable(s.hub.clone(), c.port.unwrap_or(crate::devices::DEFAULT_PORT)).await {
        Ok(st) => Json(st).into_response(),
        Err(e) => error(StatusCode::CONFLICT, e),
    }
}

async fn settings_put(State(s): State<AppState>, Json(changes): Json<serde_json::Map<String, serde_json::Value>>) -> Response {
    let Some(a) = s.admin.clone() else { return no_admin() };
    match tokio::task::spawn_blocking(move || a.update(&changes)).await {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => error(StatusCode::BAD_REQUEST, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn data_prune(State(s): State<AppState>) -> Response {
    let Some(a) = s.admin.clone() else { return no_admin() };
    match tokio::task::spawn_blocking(move || a.prune_now()).await {
        Ok(Ok(n)) => Json(json!({ "removed": n })).into_response(),
        Ok(Err(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn data_clear(State(s): State<AppState>) -> Response {
    let Some(a) = s.admin.clone() else { return no_admin() };
    match tokio::task::spawn_blocking(move || a.clear_all()).await {
        Ok(Ok(n)) => Json(json!({ "removed": n })).into_response(),
        Ok(Err(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// The browser SDK (`sdks/browser/glint.js`), for a `<script>` tag in a page under development.
async fn browser_js() -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
            // Pages that are cross-origin isolated (WordPress's block editor is) may only load
            // scripts from other origins that allow it.
            (header::HeaderName::from_static("cross-origin-resource-policy"), "cross-origin"),
        ],
        include_str!("../../../sdks/browser/glint.js"),
    )
        .into_response()
}

/// The window, with a Content-Security-Policy: its two inline scripts run by a nonce made for
/// this response, so markup that an event slipped past `esc` cannot run script and reach the
/// control API. Styles stay inline (style="" is how the page lays out).
async fn index(headers: HeaderMap) -> Response {
    let nonce = crate::devices::new_token();
    let html = crate::INDEX_HTML.replace("<script>", &format!("<script nonce=\"{nonce}\">"));
    let mut r = Html(html).into_response();
    if let Ok(v) = header::HeaderValue::from_str(&csp(&nonce, headers.get(header::HOST).and_then(|h| h.to_str().ok()))) {
        r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
    }
    r
}

fn csp(nonce: &str, host: Option<&str>) -> String {
    // 'self' covers ws: only in newer engines; name the socket's origin too. ipc: is how the
    // desktop app's window talks to Tauri. The guard already
    // checked Host against the allowlist; this only keeps odd characters out of the header.
    let ws = host.filter(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(c))).map(|h| format!(" ws://{h} wss://{h}")).unwrap_or_default();
    format!(
        "default-src 'self'; script-src 'nonce-{nonce}'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' data: https://fonts.gstatic.com; img-src 'self' data: blob:; connect-src 'self'{ws} ipc: http://ipc.localhost; object-src 'none'; base-uri 'none'; form-action 'self'"
    )
}

async fn info(State(s): State<AppState>) -> Json<serde_json::Value> {
    let d = crate::devices::status();
    let devices = json!({ "enabled": d.enabled, "port": d.port, "address": d.address, "since": d.since, "accepted": d.accepted });
    Json(json!({
        "name": "glint",
        "version": env!("CARGO_PKG_VERSION"),
        // Lets `glint install` stop exactly this glintd before the login service takes the port.
        "pid": std::process::id(),
        "protocol": [PROTOCOL_VERSION],
        "adapters": *s.adapters,
        "data": s.admin.as_ref().map(|a| a.settings()["data"].clone()),
        "settings": s.admin.as_ref().map(|a| a.settings()["settings"].clone()),
        "kinds": KNOWN_KINDS,
        // The phones listener, without its token: the window and `glint doctor` show it while on.
        "devices": devices,
    }))
}

async fn ingest(State(s): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let hub = s.hub;
    let ct = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
    let decoded = match native::decode(&body, ct) {
        Ok(d) => d,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
    };
    let mut events = hub.normalise(decoded.envelopes);
    if s.remote {
        // Set here, never trusted from the sender: /v1/source reads less for these.
        for e in &mut events {
            e.meta.extra.insert(crate::source::VIA_KEY.into(), serde_json::Value::from("remote"));
        }
    }
    warn_eval_leak(&events);
    let ids: Vec<String> = events.iter().map(|e| e.id.clone()).collect();
    match hub.submit(events).await {
        Ok(()) => {}
        Err(e) => return submit_error(&e),
    }
    (
        StatusCode::ACCEPTED,
        Json(json!({ "accepted": ids.len(), "ids": ids, "rejected": decoded.rejected })),
    )
        .into_response()
}

/// Benchmark runs (examples/agent-eval) name their projects `glint-eval-…` and belong in a sandbox
/// glintd with its own GLINT_DB. One arriving at the glintd that keeps the default database is a
/// leak into someone's real Glint: say so in the log, once per project, so it gets cleaned up.
fn warn_eval_leak(events: &[glint_protocol::Envelope]) {
    static SEEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    if std::env::var_os("GLINT_DB").is_some() {
        return;
    }
    for e in events.iter().filter(|e| e.project.starts_with("glint-eval-")) {
        let mut seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
        if !seen.contains(&e.project) {
            seen.push(e.project.clone());
            tracing::warn!(project = %e.project, "benchmark events reached the default glintd; point the run at a sandbox glintd and clear this project");
        }
    }
}

#[derive(serde::Deserialize)]
struct RunsParams {
    project: Option<String>,
    limit: Option<usize>,
    /// `only`: agent sessions; `all`: program runs and agent sessions; else program runs.
    agents: Option<String>,
    /// Only runs of this W3C trace: a browser page and the requests it made.
    trace: Option<String>,
}

/// Most recently active runs, newest first (`docs/PROTOCOL.md` §7). Program runs only, unless
/// `agents` asks for agent sessions.
async fn runs(State(hub): State<Hub>, QueryParams(p): QueryParams<RunsParams>) -> Response {
    let agents = match p.agents.as_deref() {
        Some("only") => Some(true),
        Some("all") => None,
        _ => Some(false),
    };
    match hub.runs_where(p.project.filter(|s| !s.is_empty()), agents, p.trace.filter(|s| !s.is_empty()), p.limit.unwrap_or(50).clamp(1, 5000)).await {
        Ok(runs) => Json(json!({ "runs": runs })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct DiffParams {
    run: String,
    base: Option<String>,
    project: Option<String>,
}

/// A run against the last passing run of the same thing, or against `base`
/// (`glint_core::diff`): `{"diff": …}`, 404 for an unknown run.
async fn run_diff(State(hub): State<Hub>, QueryParams(p): QueryParams<DiffParams>) -> Response {
    let base = p.base.filter(|s| !s.is_empty());
    match hub.run_diff(p.run.clone(), base, p.project.filter(|s| !s.is_empty())).await {
        Ok(Some(d)) => Json(json!({ "diff": d })).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, format!("no run {}", p.run)),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct FindingsParams {
    project: String,
}

/// What is worth a look though nothing failed (`glint_core::findings`): N+1 queries, slow SQL,
/// runs much slower than usual, flaky tests and requests. Last 7 days, newest first.
async fn findings(State(hub): State<Hub>, QueryParams(p): QueryParams<FindingsParams>) -> Response {
    match hub.findings(p.project).await {
        Ok(list) => Json(json!({ "findings": *list })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// Every project, most recently active first, with its kind, run counts and open problems: what
/// the project menu lists (`glint_core::grouping::catalog`).
async fn projects(State(hub): State<Hub>) -> Response {
    match hub.catalog().await {
        Ok(c) => Json(json!({ "projects": c.projects })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct PrefsBody {
    pinned: Option<bool>,
    hidden: Option<bool>,
    /// A test runner for the project's regression tests; `""`: Glint decides again.
    runner: Option<String>,
}

/// Pins or hides a project in the menu: `{"pinned": true}`, `{"hidden": false}`; chooses its test
/// runner: `{"runner": "vitest"}`, `{"runner": ""}` for automatic.
async fn project_prefs(State(hub): State<Hub>, Path(name): Path<String>, Json(b): Json<PrefsBody>) -> Response {
    let c = match hub.catalog().await {
        Ok(c) => c,
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let Some(p) = c.get(&name) else { return error(StatusCode::NOT_FOUND, format!("no project {name}")) };
    let project = p.project.clone();
    let runner = match b.runner.map(|r| r.trim().to_owned()) {
        None => hub.project_prefs(&project).await.ok().and_then(|x| x.runner),
        Some(r) if r.is_empty() || r == "auto" => None,
        Some(r) if glint_env::detect::RUNNERS.contains(&r.as_str()) => Some(r),
        Some(r) => return error(StatusCode::BAD_REQUEST, format!("unknown runner `{r}`: {}", glint_env::detect::RUNNERS.join(", "))),
    };
    let prefs = glint_core::ProjectPrefs { pinned: b.pinned.unwrap_or(p.pinned), hidden: b.hidden.unwrap_or(p.hidden), runner };
    match hub.set_project_prefs(project.clone(), prefs.clone()).await {
        Ok(()) => Json(json!({ "project": project, "pinned": prefs.pinned, "hidden": prefs.hidden, "runner": prefs.runner })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// Deletes every event of a project (and of the names folded into it).
async fn project_clear(State(hub): State<Hub>, Path(name): Path<String>) -> Response {
    match hub.clear_project(&name).await {
        Ok(n) => Json(json!({ "removed": n })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct ProblemsParams {
    project: Option<String>,
    /// Only problems seen in the last `days` days (default 7; 0: all kept).
    days: Option<i64>,
    signature: Option<String>,
    limit: Option<usize>,
    /// `true`: only failures expected in passing test runs, which are otherwise left out.
    #[serde(default)]
    expected: Option<String>,
}

/// Failures grouped by signature, most recently seen first (`docs/PROTOCOL.md` §7).
async fn problems(State(hub): State<Hub>, QueryParams(p): QueryParams<ProblemsParams>) -> Response {
    let days = p.days.unwrap_or(glint_core::grouping::OPEN_DAYS);
    let f = glint_core::ProblemFilter {
        projects: Vec::new(),
        since: (days > 0).then(|| chrono::Utc::now() - chrono::Duration::days(days)),
        signature: p.signature.filter(|s| !s.is_empty()),
        expected: matches!(p.expected.as_deref(), Some("" | "1" | "true" | "yes")),
        limit: p.limit.unwrap_or(100).clamp(1, 1000),
    };
    match hub.problems(p.project.filter(|s| !s.is_empty()), f).await {
        Ok(list) => Json(json!({ "problems": list })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct TestRunsParams {
    project: Option<String>,
    id: Option<String>,
    run: Option<String>,
    limit: Option<usize>,
}

/// Test commands that passed while programs recorded failures, newest first, each with those
/// failures by signature (`new` when no earlier passing test run had it). `id`: one test run;
/// `run`: those with a failure from that run.
async fn test_runs(State(hub): State<Hub>, QueryParams(p): QueryParams<TestRunsParams>) -> Response {
    let f = glint_core::TestRunFilter {
        projects: Vec::new(),
        id: p.id.filter(|s| !s.is_empty()),
        run: p.run.filter(|s| !s.is_empty()),
        limit: p.limit.unwrap_or(20).clamp(1, 500),
    };
    match hub.test_runs(p.project.filter(|s| !s.is_empty()), f).await {
        Ok(list) => Json(json!({ "tests": list })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- eval datasets (glint_core::evals)

#[derive(serde::Deserialize)]
struct EvalParams {
    project: Option<String>,
    /// For DELETE: one case id; without it the whole dataset goes.
    id: Option<String>,
}

/// `GET /v1/evals`: datasets, most recently added to first.
async fn eval_datasets(State(hub): State<Hub>, QueryParams(p): QueryParams<EvalParams>) -> Response {
    match hub.eval_datasets(p.project.filter(|s| !s.is_empty())).await {
        Ok(d) => Json(json!({ "datasets": d })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// `GET /v1/evals/{dataset}`: its cases, oldest first, each as its export line.
async fn eval_cases(State(hub): State<Hub>, Path(dataset): Path<String>, QueryParams(p): QueryParams<EvalParams>) -> Response {
    match hub.eval_list(dataset, p.project.filter(|s| !s.is_empty())).await {
        Ok(cases) => Json(json!({ "cases": cases.iter().map(glint_core::evals::EvalCase::export_line).collect::<Vec<_>>() })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct EvalAdd {
    ids: Vec<String>,
    label: Option<String>,
    note: Option<String>,
}

/// `POST /v1/evals/{dataset}` `{ids, label?, note?}` → `{added, skipped}`.
async fn eval_add(State(hub): State<Hub>, Path(dataset): Path<String>, Json(b): Json<EvalAdd>) -> Response {
    let label = match b.label.as_deref().map(glint_core::evals::Label::parse) {
        None => glint_core::evals::Label::Unlabeled,
        Some(Some(l)) => l,
        Some(None) => return error(StatusCode::BAD_REQUEST, "label must be fail, pass or unlabeled".into()),
    };
    if !glint_core::evals::valid_dataset(&dataset) {
        return error(StatusCode::BAD_REQUEST, format!("invalid dataset name `{dataset}`"));
    }
    match hub.eval_add(dataset, b.ids, label, b.note).await {
        Ok((added, skipped)) => Json(json!({ "added": added, "skipped": skipped })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// `DELETE /v1/evals/{dataset}[?id=<case>]` → `{removed}`.
async fn eval_remove(State(hub): State<Hub>, Path(dataset): Path<String>, QueryParams(p): QueryParams<EvalParams>) -> Response {
    match hub.eval_remove(dataset, p.id.into_iter().filter(|s| !s.is_empty()).collect()).await {
        Ok(n) => Json(json!({ "removed": n })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn list(State(hub): State<Hub>, QueryParams(q): QueryParams<Query>) -> Response {
    match hub.query(q).await {
        Ok(events) => Json(json!({ "events": events })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn one(State(hub): State<Hub>, Path(id): Path<String>) -> Response {
    match hub.get(id).await {
        Ok(Some(e)) => Json(e).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "no such event".into()),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn stream(State(s): State<AppState>, QueryParams(q): QueryParams<Query>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| pump(socket, s.hub, s.stop, q))
}

/// Sends every stored event matching `filter` until either side goes away. A client that
/// falls too far behind is told how many events it skipped, then continues live.
async fn pump(socket: WebSocket, hub: Hub, mut stop: watch::Receiver<bool>, filter: Query) {
    let mut events = hub.subscribe();
    drop(hub);
    let (mut tx, mut rx) = socket.split();
    loop {
        tokio::select! {
            // Drop the watch guard inside the branch future; it is not Send.
            () = async { let _ = stop.wait_for(|s| *s).await; } => {
                let _ = tx.send(Message::Close(None)).await;
                break;
            }
            got = events.recv() => {
                let text = match got {
                    Ok(e) if filter.matches(&e) => match serde_json::to_string(&*e) {
                        Ok(t) => t,
                        Err(_) => continue,
                    },
                    Ok(_) => continue,
                    Err(RecvError::Lagged(n)) => json!({ "glint": "lagged", "skipped": n }).to_string(),
                    Err(RecvError::Closed) => break,
                };
                if tx.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            msg = rx.next() => match msg {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
        }
    }
}

/// Coding-agent hooks, forwarded raw by `glint hook`. Answers fast: the agent is waiting.
async fn hook(State(hub): State<Hub>, Path(agent): Path<String>, body: Bytes) -> Response {
    use glint_ingest::agent::claude_code::{AGENTS, decode_as};
    // Every agent's hooks arrive in Claude Code's shape: `glint hook --agent …` translates them.
    let decoded = match agent.as_str() {
        a if AGENTS.contains(&a) => decode_as(&body, a).map_err(|e| e.to_string()),
        other => return error(StatusCode::NOT_FOUND, format!("no hook adapter for `{other}` (known: {})", AGENTS.join(", "))),
    };
    let incoming = match decoded {
        Ok(v) => v,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let passed = glint_ingest::agent::claude_code::passed_test(&body);
    let events = hub.normalise(incoming);
    let n = events.len();
    // Before the result is stored and streamed: a window that reloads on it already sees the
    // failures of a passing test run as expected.
    if let Some(t) = passed {
        passed_test(&hub, t, &agent).await;
    }
    match hub.submit(events).await {
        Ok(()) => Json(json!({ "accepted": n })).into_response(),
        Err(e) => submit_error(&e),
    }
}

/// A test command passed: what its processes recorded from its start (the stored PreToolUse)
/// until now is expected in tests. Best effort; the hook's answer never waits on an error here.
async fn passed_test(hub: &Hub, t: glint_ingest::agent::claude_code::PassedTest, agent: &str) {
    let Ok(Some(call)) = hub.get(t.call_id.clone()).await else { return };
    let at = |d: chrono::DateTime<chrono::Utc>| d.to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
    // A second of slack for an event a process stamped just before it exited.
    let run = glint_core::TestRun {
        id: t.call_id,
        project: call.project.clone(),
        command: t.command,
        cwd: t.cwd,
        started: at(call.ts),
        ended: at(chrono::Utc::now() + chrono::Duration::seconds(1)),
        source: agent.to_owned(),
        session: Some(t.session),
        ..glint_core::TestRun::default()
    };
    if let Err(e) = hub.passed_test(run).await {
        tracing::warn!(%e, "a passing test run was not recorded");
    }
}

async fn pauses(State(hub): State<Hub>) -> Json<serde_json::Value> {
    Json(json!({ "pauses": hub.control().pending() }))
}

#[derive(serde::Deserialize)]
struct WaitParams {
    timeout_s: Option<u64>,
}

/// Long-poll for a pause's answer (`docs/PROTOCOL.md` §5.1): 200 with the answer, 204 while
/// still paused, 404 when the pause is unknown (the client should continue).
async fn wait_pause(State(hub): State<Hub>, Path(id): Path<String>, QueryParams(p): QueryParams<WaitParams>) -> Response {
    let timeout = std::time::Duration::from_secs(p.timeout_s.unwrap_or(30).clamp(1, 60));
    match hub.control().wait(&id, timeout).await {
        PauseState::Resolved(r) => Json(r).into_response(),
        PauseState::Pending => StatusCode::NO_CONTENT.into_response(),
        PauseState::Unknown => error(StatusCode::NOT_FOUND, format!("no pause with id `{id}`")),
    }
}

#[derive(serde::Deserialize, Default)]
struct ResumeBody {
    value: Option<serde_json::Value>,
    #[serde(default)]
    stop: bool,
    by: Option<String>,
}

async fn resume(State(hub): State<Hub>, Path(id): Path<String>, body: Bytes) -> Response {
    let b: ResumeBody = if body.is_empty() {
        ResumeBody::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
        }
    };
    let r = if b.stop { Resolution::Stop } else { Resolution::Continue { value: b.value } };
    let by = match b.by.as_deref() {
        Some("ui") => "ui",
        _ => "api",
    };
    match hub.resume(&id, r, by).await {
        Ok(info) => Json(json!({ "resumed": info.id })).into_response(),
        Err(ResumeError::Resolve(e @ ResolveError::Unknown(_))) => error(StatusCode::NOT_FOUND, e.to_string()),
        Err(ResumeError::Resolve(e @ ResolveError::AlreadyResolved(_))) => error(StatusCode::CONFLICT, e.to_string()),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct McpParams {
    /// `/mcp?project=shop`: a per-project server entry for clients that name no workspace.
    project: Option<String>,
}

/// MCP over Streamable HTTP: JSON in, JSON out. The exception is the first tool call of a
/// session whose project is unknown: if the client takes SSE, the reply is a stream that first
/// asks the client for its workspace roots (`roots/list`, answered by its next POST), then
/// carries the tool's answer, scoped to that workspace's project.
async fn mcp(State(s): State<AppState>, QueryParams(p): QueryParams<McpParams>, headers: HeaderMap, body: Bytes) -> Response {
    let msg: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(glint_mcp::error(serde_json::Value::Null, -32700, &format!("parse error: {e}")))).into_response(),
    };
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned).filter(|v| !v.is_empty());
    let project = header("x-glint-project").or(p.project.filter(|p| !p.is_empty()));
    let caller = glint_mcp::Caller { session: header("mcp-session-id"), project, root: header("x-glint-root") };
    let takes_sse = header("accept").is_some_and(|a| a.contains("text/event-stream"));
    if takes_sse
        && s.mcp.wants_roots(&msg, &caller)
        && let Some(session) = caller.session.clone()
    {
        use axum::response::sse::{Event, Sse};
        let (ask, answered) = s.mcp.roots_request(&session);
        let mcp = s.mcp.clone();
        let first = futures_util::stream::iter([Ok::<_, std::convert::Infallible>(Event::default().event("message").data(ask.to_string()))]);
        let reply = futures_util::stream::once(async move {
            let _ = tokio::time::timeout(glint_mcp::ROOTS_WAIT, answered).await;
            let out = mcp.handle_from(msg, &caller).await;
            Ok(Event::default().event("message").data(out.reply.unwrap_or_default().to_string()))
        });
        return Sse::new(first.chain(reply)).into_response();
    }
    let out = s.mcp.handle_from(msg, &caller).await;
    match out.reply {
        Some(reply) => {
            let mut res = Json(reply).into_response();
            if let Some(v) = out.session.and_then(|sid| axum::http::HeaderValue::from_str(&sid).ok()) {
                res.headers_mut().insert("mcp-session-id", v);
            }
            res
        }
        None => StatusCode::ACCEPTED.into_response(),
    }
}

// ---- what agents did with Glint (glint_core::agents)

#[derive(serde::Deserialize)]
struct StatsParams {
    days: Option<u32>,
    project: Option<String>,
    within_min: Option<u64>,
}

/// `GET /v1/agents/stats?days=7&project=&within_min=10`: agents, tool calls, hook actions and
/// how fast failures reached an agent, per day and project.
async fn agent_stats(State(hub): State<Hub>, QueryParams(p): QueryParams<StatsParams>) -> Response {
    let days = p.days.unwrap_or(7).clamp(1, 3650);
    match hub.agent_stats(days, p.project.filter(|s| !s.is_empty()), p.within_min.unwrap_or(10).clamp(1, 1440)).await {
        Ok(st) => Json(st).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(serde::Deserialize)]
struct ReadsParams {
    run: String,
}

/// `GET /v1/agents/reads?run=R`: which events of a run agents saw, and when.
#[derive(serde::Deserialize)]
struct SessionsParams {
    days: Option<u32>,
    project: Option<String>,
    limit: Option<usize>,
}

/// Coding-agent sessions, newest first, with what each was shown (the Agents area).
async fn agent_sessions(State(hub): State<Hub>, QueryParams(p): QueryParams<SessionsParams>) -> Response {
    match hub.agent_sessions(p.days.unwrap_or(7).clamp(1, 365), p.project.filter(|s| !s.is_empty()), p.limit.unwrap_or(100).clamp(1, 500), 3).await {
        Ok(sessions) => Json(json!({ "sessions": sessions })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn agent_reads(State(hub): State<Hub>, QueryParams(p): QueryParams<ReadsParams>) -> Response {
    match hub.reads_in_run(p.run).await {
        Ok(reads) => Json(json!({ "reads": reads })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// `POST /v1/agents/activity`: one activity or a list, from `glint hook` (what it told the agent).
async fn agent_activity(State(hub): State<Hub>, body: Bytes) -> Response {
    let v: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
    };
    let list = match v {
        serde_json::Value::Array(items) => items,
        one => vec![one],
    };
    let mut parsed = Vec::with_capacity(list.len());
    for item in list.into_iter().take(100) {
        match serde_json::from_value::<glint_core::agents::Activity>(item) {
            // Only hooks report here; MCP calls are recorded by the MCP server itself.
            Ok(a) if a.action.starts_with("hook.") => parsed.push(glint_core::agents::Activity { error_events: 0, ..a }),
            Ok(a) => return error(StatusCode::BAD_REQUEST, format!("unexpected action `{}` (hook.* only)", a.action)),
            Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
        }
    }
    let n = parsed.len();
    hub.record_activity(parsed).await;
    Json(json!({ "accepted": n })).into_response()
}

/// Why events were not taken. A full writer queue is `429` with `Retry-After`: clients drop
/// those events quietly (`docs/PROTOCOL.md` §2).
pub(crate) fn submit_error(e: &SubmitError) -> Response {
    let status = match e {
        SubmitError::Busy => StatusCode::TOO_MANY_REQUESTS,
        SubmitError::Closed => StatusCode::SERVICE_UNAVAILABLE,
        SubmitError::NotStored(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let mut r = error(status, e.to_string());
    if matches!(e, SubmitError::Busy) {
        r.headers_mut().insert(header::RETRY_AFTER, header::HeaderValue::from_static("1"));
    }
    r
}

pub(crate) fn error(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

#[derive(serde::Deserialize)]
struct ReplayParams {
    run: String,
    project: Option<String>,
}

/// `GET /v1/replay?run=` → the request a run recorded, as curl, with its placeholders and the
/// replays made of it so far (PROTOCOL.md §7.3).
async fn replay_get(State(hub): State<Hub>, QueryParams(p): QueryParams<ReplayParams>) -> Response {
    let project = p.project.filter(|s| !s.is_empty());
    match glint_mcp::replay::find(&hub, &p.run, project.clone()).await {
        Ok(r) => {
            let target = glint_mcp::replay::target(&glint_mcp::replay::plain(&r.url, "x"));
            let replays = glint_mcp::replay::replays_of(&hub, &r.run, Some(r.project.clone())).await;
            Json(json!({
                "run": r.run,
                "project": r.project,
                "event": r.event,
                "method": r.method,
                "url": glint_mcp::replay::plain(&r.url, glint_core::redact::MARKER),
                "status": r.status,
                "curl": glint_mcp::replay::curl(&r),
                "fill": r.secrets.iter().map(|(n, at)| json!({ "name": n, "at": at })).collect::<Vec<_>>(),
                "body_note": r.body_note,
                "safe": r.is_safe_method(),
                "replayable": target.is_ok(),
                "why_not": target.err(),
                "replays": replays,
            }))
            .into_response()
        }
        Err(e) => error(StatusCode::NOT_FOUND, e),
    }
}

#[derive(serde::Deserialize)]
struct ReplayBody {
    run: String,
    project: Option<String>,
    #[serde(flatten)]
    options: glint_mcp::replay::Options,
}

/// `POST /v1/replay {run, fill?, confirm?}` → sends the recorded request again to this machine
/// and answers with the new run. 409 with `error: needs_values | needs_confirm` when the caller
/// must fill in redacted values or confirm a method that may change data.
async fn replay_post(State(hub): State<Hub>, Json(b): Json<ReplayBody>) -> Response {
    use glint_mcp::replay::Refusal;
    let r = match glint_mcp::replay::find(&hub, &b.run, b.project.filter(|s| !s.is_empty())).await {
        Ok(r) => r,
        Err(e) => return error(StatusCode::NOT_FOUND, e),
    };
    match glint_mcp::replay::replay(&hub, &r, &b.options).await {
        Ok(done) => Json(done).into_response(),
        Err(refusal) => {
            let status = match refusal {
                Refusal::NeedsValues { .. } | Refusal::NeedsConfirm { .. } => StatusCode::CONFLICT,
                Refusal::Refused { .. } => StatusCode::BAD_REQUEST,
            };
            (status, Json(refusal)).into_response()
        }
    }
}

/// `GET /v1/testgen?run=|id=&runner=&what=` → a regression test to paste. Glint writes nothing.
async fn testgen(State(hub): State<Hub>, QueryParams(a): QueryParams<glint_mcp::testgen::Ask>) -> Response {
    match glint_mcp::testgen::generate(&hub, &a).await {
        Ok(g) => Json(g).into_response(),
        Err(e) => error(StatusCode::NOT_FOUND, e),
    }
}
