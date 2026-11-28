//! OTLP/HTTP receiver (`/v1/traces`, `/v1/logs`; `/v1/metrics` is accepted and dropped), in
//! protobuf or JSON, plain or gzip. It answers on glintd's own port and on `127.0.0.1:4318`, so
//! any OpenTelemetry SDK's default HTTP exporter reaches it: `OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:23600`.
//! Who may post without `X-Glint`: `guard::otlp_from_a_program`.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use glint_core::Hub;
use glint_ingest::otlp;
use glint_protocol::{IncomingEnvelope, MAX_BODY_BYTES};

/// The routes, for the main router and the 4318 listener.
pub fn routes(hub: Hub) -> Router {
    Router::new()
        .route("/v1/traces", post(traces))
        .route("/v1/logs", post(logs))
        .route("/v1/metrics", post(metrics))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(hub)
}

async fn traces(State(hub): State<Hub>, headers: HeaderMap, body: Bytes) -> Response {
    receive(hub, &headers, &body, otlp::decode_traces, Signal::Traces).await
}

async fn logs(State(hub): State<Hub>, headers: HeaderMap, body: Bytes) -> Response {
    receive(hub, &headers, &body, otlp::decode_logs, Signal::Logs).await
}

#[derive(Clone, Copy, PartialEq)]
enum Signal {
    Traces,
    Logs,
}

/// Frameworks log the exception that ends a request (Flask's "Exception on /boom", Spring's
/// "Servlet.service() threw exception", ASP.NET Core's "An unhandled exception has occurred")
/// after the request span recorded it. That record is the crash told twice, not an error the
/// program caught and went on from. So an exception logged inside a trace is held for
/// [`HOLD`] (span exporters batch every 5 s by default) and dropped when that trace recorded an
/// exception of the same class on a span; else it is stored as a handled error.
const HOLD: Duration = Duration::from_secs(7);

/// `(run, class)` of exceptions recorded on spans in the last minute.
static THROWN: LazyLock<Mutex<HashMap<(String, String), Instant>>> = LazyLock::new(Mutex::default);

fn key(e: &IncomingEnvelope) -> Option<(String, String)> {
    let class = e.payload.get("class").and_then(serde_json::Value::as_str)?;
    Some((e.run.clone()?, class.to_owned()))
}

fn logged(e: &IncomingEnvelope) -> bool {
    e.kind == "core.exception" && e.meta.label.as_deref() == Some("logged") && e.run.is_some()
}

fn remember_thrown(events: &[IncomingEnvelope]) {
    let now = Instant::now();
    let mut thrown = THROWN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    thrown.retain(|_, at| now.duration_since(*at) < Duration::from_secs(60));
    for k in events.iter().filter(|e| e.kind == "core.exception").filter_map(key) {
        thrown.insert(k, now);
    }
}

fn was_thrown(e: &IncomingEnvelope) -> bool {
    key(e).is_some_and(|k| THROWN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&k))
}

/// Stores the held records whose trace did not throw them, once [`HOLD`] has passed.
fn hold(hub: Hub, held: Vec<IncomingEnvelope>, wait: Duration) {
    tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        let keep: Vec<IncomingEnvelope> = held.into_iter().filter(|e| !was_thrown(e)).collect();
        if !keep.is_empty() {
            let events = hub.normalise(keep);
            if let Err(e) = hub.submit(events).await {
                tracing::warn!(error = %e, "could not store logged exceptions from OpenTelemetry");
            }
        }
    });
}

/// Glint is not a metrics store. SDKs that export metrics by default (Java's agent does) get a
/// success, so they don't retry or log errors, and nothing is kept.
async fn metrics(headers: HeaderMap) -> Response {
    ok(json_body(&headers))
}

type Decoder = fn(&[u8], Option<&str>) -> Result<Vec<IncomingEnvelope>, otlp::OtlpError>;

fn json_body(headers: &HeaderMap) -> bool {
    headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|c| c.trim_start().to_ascii_lowercase().starts_with("application/json"))
}

/// An empty Export*ServiceResponse: zero bytes in protobuf, `{}` in JSON.
fn ok(json: bool) -> Response {
    if json {
        ([(header::CONTENT_TYPE, "application/json")], "{}").into_response()
    } else {
        ([(header::CONTENT_TYPE, "application/x-protobuf")], Vec::<u8>::new()).into_response()
    }
}

/// The body as sent, or gunzipped (`Content-Encoding: gzip`, which several SDKs use by default),
/// never past the size limit of an uncompressed request.
fn body_of(headers: &HeaderMap, body: &[u8]) -> Result<Vec<u8>, (StatusCode, String)> {
    let encoding = headers.get(header::CONTENT_ENCODING).and_then(|v| v.to_str().ok()).unwrap_or("identity").trim().to_ascii_lowercase();
    match encoding.as_str() {
        "" | "identity" => Ok(body.to_vec()),
        "gzip" | "x-gzip" => {
            let mut out = Vec::new();
            let limit = u64::try_from(MAX_BODY_BYTES).unwrap_or(u64::MAX);
            flate2::read::MultiGzDecoder::new(body)
                .take(limit + 1)
                .read_to_end(&mut out)
                .map_err(|e| (StatusCode::BAD_REQUEST, format!("glint: not valid gzip: {e}")))?;
            if out.len() > MAX_BODY_BYTES {
                return Err((StatusCode::PAYLOAD_TOO_LARGE, "glint: OTLP request larger than the limit once unzipped".to_owned()));
            }
            Ok(out)
        }
        other => Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, format!("glint: OTLP compression `{other}` is not supported; use gzip or none"))),
    }
}

async fn receive(hub: Hub, headers: &HeaderMap, body: &[u8], decode: Decoder, signal: Signal) -> Response {
    let body = match body_of(headers, body) {
        Ok(b) => b,
        Err(r) => return r.into_response(),
    };
    let ct = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
    let mut incoming = match decode(&body, ct) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    };
    match signal {
        Signal::Traces => remember_thrown(&incoming),
        Signal::Logs => {
            let (held, now): (Vec<_>, Vec<_>) = incoming.into_iter().partition(logged);
            incoming = now;
            let (twice, held): (Vec<_>, Vec<_>) = held.into_iter().partition(was_thrown);
            drop(twice);
            if !held.is_empty() {
                hold(hub.clone(), held, HOLD);
            }
        }
    }
    let events = hub.normalise(incoming);
    if let Err(e) = hub.submit(events).await {
        return crate::routes::submit_error(&e);
    }
    ok(json_body(headers))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn exception(run: &str, class: &str, label: Option<&str>) -> IncomingEnvelope {
        let mut e: IncomingEnvelope = serde_json::from_value(json!({ "kind": "core.exception", "run": run, "payload": { "class": class } })).unwrap();
        e.meta.label = label.map(str::to_owned);
        e
    }

    #[test]
    fn a_crash_a_framework_also_logged_is_told_once() {
        let crash = exception("otel-t-crash", "ZeroDivisionError", None);
        let relogged = exception("otel-t-crash", "ZeroDivisionError", Some("logged"));
        let caught = exception("otel-t-crash", "KeyError", Some("logged"));
        let elsewhere = exception("otel-t-other", "ZeroDivisionError", Some("logged"));
        assert!(logged(&relogged) && !logged(&crash));
        remember_thrown(&[crash]);
        assert!(was_thrown(&relogged));
        assert!(!was_thrown(&caught) && !was_thrown(&elsewhere));
    }
}
