//! `GET /v1/failures/file?project=&file=&days=`: how often a source file failed lately, for the
//! one line `glint hook` adds when an agent opens or edits that file ("this file failed 3 times,
//! last: KeyError: 'gbp' at line 12, 2 h ago"). The file is where a failure was thrown or any app
//! frame of its stack; a browser frame (a URL) matches by its path's end.

use axum::Json;
use axum::extract::{Query as QueryParams, State};
use axum::response::{IntoResponse, Response};
use glint_core::{Hub, Query};
use glint_protocol::Envelope;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct Params {
    project: String,
    file: String,
    days: Option<i64>,
}

/// Failures read per request, newest first.
const READ: usize = 500;

fn matches(frame_file: &str, file: &str) -> bool {
    if frame_file == file {
        return true;
    }
    // http://127.0.0.1:8080/js/money.js against /repo/public/js/money.js
    if let Some(rest) = frame_file.split_once("://").map(|(_, r)| r)
        && let Some(i) = rest.find('/')
    {
        let path = rest[i..].split(['?', '#']).next().unwrap_or("");
        return path.len() > 1 && file.ends_with(path);
    }
    false
}

/// The line of `file` in `e`'s stack (first app frame in it), with that frame's values.
fn hit(e: &Envelope, file: &str) -> Option<(Option<u64>, Option<String>)> {
    let frames = e.payload.get("frames").and_then(Value::as_array)?;
    let f = frames.iter().find(|f| f.get("vendor") != Some(&Value::Bool(true)) && f.get("file").and_then(Value::as_str).is_some_and(|x| matches(x, file)))?;
    let vars = f.get("vars").and_then(Value::as_object).map(|m| {
        m.iter().filter_map(|(k, v)| v.as_str().map(|v| format!("{k}={v}"))).collect::<Vec<_>>().join("  ")
    });
    Some((f.get("line").and_then(Value::as_u64), vars.filter(|v| !v.is_empty())))
}

pub async fn file_failures(State(hub): State<Hub>, QueryParams(p): QueryParams<Params>) -> Response {
    let days = p.days.unwrap_or(7).clamp(1, 90);
    let since = chrono::Utc::now() - chrono::Duration::days(days);
    let q = Query { project: Some(p.project.clone()), failures: true, limit: Some(READ), ..Query::default() };
    let events = match hub.query(q).await {
        Ok(v) => v,
        Err(e) => return (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };
    let mut count = 0;
    let mut last: Option<Value> = None;
    for e in events.iter().rev().filter(|e| e.ts > since) {
        let Some((line, values)) = hit(e, &p.file) else { continue };
        count += 1;
        if last.is_none() {
            let pl = &e.payload;
            let what = match (pl["class"].as_str(), pl["message"].as_str()) {
                (Some(c), Some(m)) => format!("{c}: {m}"),
                (None, Some(m)) => m.to_owned(),
                (Some(c), None) => c.to_owned(),
                _ => e.kind.clone(),
            };
            last = Some(json!({
                "id": e.id, "what": what.chars().take(100).collect::<String>(), "line": line,
                "minutes_ago": (chrono::Utc::now() - e.ts).num_minutes(), "values": values,
            }));
        }
    }
    Json(json!({ "count": count, "days": days, "last": last })).into_response()
}

#[cfg(test)]
mod tests {
    #[test]
    fn urls_match_by_their_paths_end() {
        assert!(super::matches("/r/a.py", "/r/a.py"));
        assert!(super::matches("http://127.0.0.1:8080/js/money.js?v=2", "/r/public/js/money.js"));
        assert!(!super::matches("http://127.0.0.1:8080/", "/r/public/js/money.js"));
        assert!(!super::matches("/r/b.py", "/r/a.py"));
    }
}
