//! `GET /v1/project/defaults?project=`: what Glint decided instead of asking
//! (docs/design/smart-defaults.md). Each value says what decided it (`glint_core::detect`).

use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::{Query as QueryParams, State};
use axum::response::{IntoResponse, Response};
use glint_core::Hub;
use glint_core::detect::{self, Confidence, Decided, Source};
use serde_json::json;

#[derive(serde::Deserialize)]
pub struct Params {
    project: Option<String>,
}

/// The checkout of a project on this machine, from its events.
pub async fn root_of(hub: &Hub, project: &str) -> Option<PathBuf> {
    glint_index::find_root(hub, project, None).await.0
}

/// The editor for a project (or for the machine without one). `root`: its checkout.
pub async fn editor_for(hub: &Hub, project: Option<&str>, root: Option<&Path>) -> Decided {
    let hosts: Vec<detect::Host> = match project {
        Some(p) => detect::hosts(hub, p).await.into_iter().map(|(_, h)| h).collect(),
        None => Vec::new(),
    };
    let env = tokio::task::spawn_blocking(detect::probe_env).await.unwrap_or_default();
    detect::editor(root, crate::source::configured_editor().as_deref(), &hosts, &env)
}

/// Every runner the evidence names for a project, best first, and its checkout.
pub async fn runners_for(hub: &Hub, project: &str, root: Option<&Path>) -> Vec<Decided> {
    let choice = hub.project_prefs(project).await.ok().and_then(|p| p.runner);
    let ev = detect::RunnerEvidence::gather(hub, project).await;
    let langs = detect::event_langs(hub, Some(project)).await;
    detect::runners(root, &ev, &langs, choice.as_deref())
}

/// The Agents view's window and project: the project's sessions, else every project's.
async fn agents(hub: &Hub, project: Option<&str>) -> serde_json::Value {
    let now = chrono::Utc::now();
    let times = |list: Vec<glint_core::agents::SessionSummary>| -> Vec<chrono::DateTime<chrono::Utc>> {
        list.iter().filter_map(|s| chrono::DateTime::parse_from_rfc3339(&s.run.last).ok().map(|t| t.with_timezone(&chrono::Utc))).collect()
    };
    let mine = match project {
        Some(p) => times(hub.agent_sessions(30, Some(p.to_owned()), 500, 0).await.unwrap_or_default()),
        None => Vec::new(),
    };
    let (days, scope) = if let (Some(p), false) = (project, mine.is_empty()) {
        (detect::agents_window(&mine, now), Decided { value: p.to_owned(), source: Source::Recorded, confidence: Confidence::High, why: "agents worked in this project".into(), also: Vec::new() })
    } else {
        let all = times(hub.agent_sessions(30, None, 500, 0).await.unwrap_or_default());
        let why = match project {
            Some(p) => format!("no agent worked in {p} in 30 days"),
            None => "no project open".into(),
        };
        (detect::agents_window(&all, now), Decided { value: String::new(), source: if project.is_some() { Source::Recorded } else { Source::Default }, confidence: Confidence::Medium, why, also: Vec::new() })
    };
    let within = Decided { value: "10".into(), source: Source::Default, confidence: Confidence::Medium, why: "a failure read within 10 minutes was read while it mattered".into(), also: Vec::new() };
    json!({ "days": days, "project": scope, "within_min": within })
}

pub async fn defaults(State(hub): State<Hub>, QueryParams(p): QueryParams<Params>) -> Response {
    let project = p.project.filter(|s| !s.is_empty());
    let root = match &project {
        Some(pr) => root_of(&hub, pr).await,
        None => None,
    };
    let editor = editor_for(&hub, project.as_deref(), root.as_deref()).await;
    let runners = match &project {
        Some(pr) => runners_for(&hub, pr, root.as_deref()).await,
        None => detect::runners(None, &detect::RunnerEvidence::default(), &[], None),
    };
    let mut langs = detect::event_langs(&hub, project.as_deref()).await;
    if langs.is_empty() && project.is_some() {
        langs = detect::event_langs(&hub, None).await;
    }
    let agents = agents(&hub, project.as_deref()).await;
    Json(json!({
        "project": project,
        "root": root,
        "editor": editor,
        "runner": runners.first(),
        "runners": runners,
        "agents": agents,
        "language": detect::language(&langs),
    }))
    .into_response()
}
