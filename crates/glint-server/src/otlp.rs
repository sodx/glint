//! OTLP/HTTP receiver (`/v1/traces`, `/v1/logs`; `/v1/metrics` is accepted and dropped), in
//! protobuf or JSON, plain or gzip. It answers on glintd's own port and on `127.0.0.1:4318`, so
//! any OpenTelemetry SDK's default HTTP exporter reaches it: `OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:23600`.
//! Who may post without `X-Glint`: `guard::otlp_from_a_program`.

use std::io::Read;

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
    receive(hub, &headers, &body, otlp::decode_traces).await
}

async fn logs(State(hub): State<Hub>, headers: HeaderMap, body: Bytes) -> Response {
    receive(hub, &headers, &body, otlp::decode_logs).await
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
fn body_of(headers: &HeaderMap, body: &[u8]) -> Result<Vec<u8>, Response> {
    let encoding = headers.get(header::CONTENT_ENCODING).and_then(|v| v.to_str().ok()).unwrap_or("identity").trim().to_ascii_lowercase();
    match encoding.as_str() {
        "" | "identity" => Ok(body.to_vec()),
        "gzip" | "x-gzip" => {
            let mut out = Vec::new();
            let limit = u64::try_from(MAX_BODY_BYTES).unwrap_or(u64::MAX);
            flate2::read::MultiGzDecoder::new(body)
                .take(limit + 1)
                .read_to_end(&mut out)
                .map_err(|e| (StatusCode::BAD_REQUEST, format!("glint: not valid gzip: {e}")).into_response())?;
            if out.len() > MAX_BODY_BYTES {
                return Err((StatusCode::PAYLOAD_TOO_LARGE, "glint: OTLP request larger than the limit once unzipped").into_response());
            }
            Ok(out)
        }
        other => Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, format!("glint: OTLP compression `{other}` is not supported; use gzip or none")).into_response()),
    }
}

async fn receive(hub: Hub, headers: &HeaderMap, body: &[u8], decode: Decoder) -> Response {
    let body = match body_of(headers, body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let ct = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
    let incoming = match decode(&body, ct) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    };
    let events = hub.normalise(incoming);
    if let Err(e) = hub.submit(events).await {
        return crate::routes::submit_error(&e);
    }
    ok(json_body(headers))
}
