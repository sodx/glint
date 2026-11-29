//! Source code next to events: `GET /v1/source` returns the lines around a call site or stack
//! frame, and `POST /v1/open` opens it in the editor. Both take an event id (and a frame index),
//! or a project and a path relative to its checkout that the fragile map indexed (ADR 0006); never
//! an arbitrary path: glintd only reads or opens files that an event on this machine named or that
//! lie in a checkout such an event pointed into.

use std::path::{Path, PathBuf};
use std::process::Command;

use axum::Json;
use axum::extract::{Query as QueryParams, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use glint_core::Hub;
use glint_protocol::Envelope;
use serde_json::{Value, json};

const CONTEXT: usize = 6;

/// `meta` key glintd sets on events that came in through a listener for other machines.
pub(crate) const VIA_KEY: &str = "glint_via";

static DEFAULT_EDITOR: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// The editor from glintd's settings, used when a request names none. Settings change it live.
pub fn set_default_editor(editor: Option<String>) {
    *DEFAULT_EDITOR.write().unwrap_or_else(|p| p.into_inner()) = editor.filter(|e| !e.is_empty());
}

/// The editor the user chose (Settings, config.toml, `GLINT_EDITOR`); `None`: Glint decides.
pub fn configured_editor() -> Option<String> {
    DEFAULT_EDITOR.read().unwrap_or_else(|p| p.into_inner()).clone().or_else(|| std::env::var("GLINT_EDITOR").ok().filter(|e| !e.is_empty()))
}
const MAX_FILE: u64 = 2 * 1024 * 1024;

#[derive(serde::Deserialize)]
pub struct Where {
    event: Option<String>,
    /// With `file` instead of `event`: a file of the project's indexed checkout.
    project: Option<String>,
    file: Option<String>,
    line: Option<u32>,
    /// Index into `payload.frames` (exceptions, traces); the event's own call site when absent.
    frame: Option<usize>,
    /// For `/v1/open`: vscode, cursor, windsurf, zed, phpstorm, idea, webstorm, pycharm, sublime.
    editor: Option<String>,
}

fn err(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({ "error": msg }))).into_response()
}

async fn locate(hub: &Hub, w: &Where) -> Result<(PathBuf, u32), (StatusCode, String)> {
    let nf = |m: &str| (StatusCode::NOT_FOUND, m.to_owned());
    let Some(event) = w.event.clone() else {
        let (Some(project), Some(file)) = (&w.project, &w.file) else { return Err((StatusCode::BAD_REQUEST, "give event, or project and file".into())) };
        let Some(path) = glint_index::resolve_file(project, file).filter(|p| p.is_file()) else { return Err(nf("not a file of the project's indexed checkout")) };
        return Ok((path, w.line.unwrap_or(1).max(1)));
    };
    let e: Envelope = match hub.get(event).await {
        Ok(Some(e)) => e,
        Ok(None) => return Err(nf("no such event")),
        Err(e) => return Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    };
    let (file, line) = match w.frame {
        Some(i) => {
            let f = e.payload.get("frames").and_then(Value::as_array).and_then(|a| a.get(i));
            (f.and_then(|f| f.get("file")).and_then(Value::as_str).map(str::to_owned), f.and_then(|f| f.get("line")).and_then(Value::as_u64))
        }
        None => (e.origin.file.clone(), e.origin.line.map(u64::from)),
    };
    let Some(file) = file else { return Err(nf("the event names no file")) };
    let path = PathBuf::from(&file);
    if !path.is_absolute() || !path.is_file() {
        return Err(nf("the file is not on this machine"));
    }
    // A container or phone may name any path; only code in a git checkout is shown for it.
    if e.meta.extra.get(VIA_KEY).and_then(Value::as_str) == Some("remote") && !in_checkout(&path) {
        return Err(nf("an event from another machine can only show files of a git checkout here"));
    }
    Ok((path, line.and_then(|l| u32::try_from(l).ok()).unwrap_or(1).max(1)))
}

/// Whether `path`, with symlinks resolved, lies in a git checkout, outside its `.git`. A checkout
/// at the home folder (dotfiles) or the file system root does not count: it would cover ~/.ssh.
fn in_checkout(path: &Path) -> bool {
    let Ok(real) = path.canonicalize() else { return false };
    let home = std::env::var_os("HOME").and_then(|h| PathBuf::from(h).canonicalize().ok());
    let Some(root) = real.ancestors().skip(1).find(|d| d.join(".git").exists()) else { return false };
    if root.parent().is_none() || home.as_deref() == Some(root) {
        return false;
    }
    real.strip_prefix(root).is_ok_and(|rel| rel.components().next().is_some_and(|c| c.as_os_str() != ".git"))
}

/// `GET /v1/source?event=&frame=` → `{file, line, start, lines}`.
pub async fn source(State(hub): State<Hub>, QueryParams(w): QueryParams<Where>) -> Response {
    let (path, line) = match locate(&hub, &w).await {
        Ok(x) => x,
        Err((code, msg)) => return err(code, &msg),
    };
    if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(u64::MAX) > MAX_FILE {
        return err(StatusCode::PAYLOAD_TOO_LARGE, "file too large");
    }
    let Ok(text) = std::fs::read(&path) else { return err(StatusCode::NOT_FOUND, "cannot read the file") };
    if text.contains(&0) {
        return err(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not a text file");
    }
    let text = String::from_utf8_lossy(&text);
    let all: Vec<&str> = text.lines().collect();
    let at = (line as usize).min(all.len().max(1));
    let start = at.saturating_sub(CONTEXT).max(1);
    let end = (at + CONTEXT).min(all.len());
    let lines: Vec<String> = all.get(start - 1..end).unwrap_or(&[]).iter().map(|l| l.chars().take(400).collect()).collect();
    Json(json!({ "file": path, "line": at, "start": start, "lines": lines })).into_response()
}

/// `POST /v1/open?event=&frame=&editor=` → opens the file at its line in the editor. Without
/// `editor`, the one Glint decides for the file's project (`glint_env::detect::editor`).
pub async fn open(State(hub): State<Hub>, QueryParams(w): QueryParams<Where>) -> Response {
    let (path, line) = match locate(&hub, &w).await {
        Ok(x) => x,
        Err((code, msg)) => return err(code, &msg),
    };
    let editor = match w.editor.clone().filter(|e| !e.is_empty()) {
        Some(e) => e,
        None => {
            let project = match &w.event {
                Some(id) => hub.get(id.clone()).await.ok().flatten().map(|e| e.project),
                None => w.project.clone(),
            };
            let root = glint_env::detect::checkout_of(&path);
            crate::defaults::editor_for(&hub, project.as_deref(), root.as_deref()).await.value
        }
    };
    let Some(url) = editor_url(&editor, &path, line) else { return err(StatusCode::BAD_REQUEST, "unknown editor") };
    let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    match Command::new(opener).arg(&url).spawn() {
        Ok(mut child) => {
            // `open` returns at once; waiting for it on a blocking thread reaps it, so each click
            // leaves no zombie process behind.
            tokio::task::spawn_blocking(move || child.wait());
            Json(json!({ "opened": path, "line": line, "editor": editor })).into_response()
        }
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &format!("{opener}: {e}")),
    }
}

/// `GET /v1/editors` → the editors found here, the default first.
pub async fn editors() -> Json<Value> {
    let mut found = installed();
    if let Some(e) = configured_editor() {
        found.retain(|x| x != &e);
        found.insert(0, e);
    }
    Json(json!({ "editors": found }))
}

/// Editors with an app bundle (macOS) or a command on PATH (elsewhere), in
/// `glint_env::detect::EDITORS` order.
pub fn installed() -> Vec<String> {
    glint_env::detect::probe_env().installed
}

fn editor_url(editor: &str, path: &Path, line: u32) -> Option<String> {
    let p = path.to_string_lossy();
    let enc = |s: &str| s.replace('%', "%25").replace(' ', "%20").replace('#', "%23").replace('?', "%3F").replace('&', "%26");
    Some(match editor {
        "vscode" | "cursor" | "windsurf" | "zed" => {
            let scheme = editor;
            let slash = if p.starts_with('/') { "" } else { "/" };
            format!("{scheme}://file{slash}{}:{line}", enc(&p))
        }
        "phpstorm" | "idea" | "webstorm" | "pycharm" => format!("{editor}://open?file={}&line={line}", enc(&p)),
        "sublime" => format!("subl://open?url=file://{}&line={line}", enc(&p)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_urls() {
        let p = Path::new("/src/my shop/a#b.php");
        assert_eq!(editor_url("vscode", p, 7).unwrap(), "vscode://file/src/my%20shop/a%23b.php:7");
        assert_eq!(editor_url("phpstorm", p, 7).unwrap(), "phpstorm://open?file=/src/my%20shop/a%23b.php&line=7");
        assert!(editor_url("notepad", p, 1).is_none());
    }
}
