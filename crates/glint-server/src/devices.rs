//! Phones on Wi-Fi: an opt-in listener for apps on physical devices (React Native, docs/capture.md).
//!
//! Off by default and never started from a config file: someone on this machine turns it on
//! (`POST /v1/devices`, `glint devices on`, the window), and it lasts until it is turned off or
//! glintd stops. Each time it starts it makes a new random token; every request must carry it as
//! `X-Glint-Token` next to `X-Glint: 1`, and may only send events (`POST /v1/events`). Nothing can
//! be read through it. The main listener stays on loopback either way.

use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use glint_core::Hub;
use serde::Serialize;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::guard::{self, Allowlist};

/// The header that carries the listener's token.
pub const TOKEN_HEADER: &str = "x-glint-token";
/// The port it listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 23601;

struct Running {
    port: u16,
    token: Arc<String>,
    since: String,
    accepted: Arc<AtomicU64>,
    stop: watch::Sender<bool>,
}

static STATE: LazyLock<Mutex<Option<Running>>> = LazyLock::new(|| Mutex::new(None));

/// What `GET /v1/devices` answers.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Status {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// This machine's address on its main network, as a phone on the same Wi-Fi reaches it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// Events taken through it since it started.
    pub accepted: u64,
}

pub fn status() -> Status {
    let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    match st.as_ref() {
        None => Status { enabled: false, port: None, address: None, since: None, token: None, accepted: 0 },
        Some(r) => Status {
            enabled: true,
            port: Some(r.port),
            address: lan_address().map(|ip| ip.to_string()),
            since: Some(r.since.clone()),
            token: Some((*r.token).clone()),
            accepted: r.accepted.load(Ordering::Relaxed),
        },
    }
}

/// Starts the listener on `0.0.0.0:port` with a new token, replacing one that runs on another
/// port. Already running on this port: keeps it and its token.
pub async fn enable(hub: Hub, port: u16) -> Result<Status, String> {
    if STATE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|r| r.port == port) {
        return Ok(status());
    }
    disable();
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = TcpListener::bind(addr).await.map_err(|e| format!("cannot listen on {addr}: {e}"))?;
    let token = Arc::new(new_token());
    let accepted = Arc::new(AtomicU64::new(0));
    let (stop, stop_rx) = watch::channel(false);
    let guard_state = DeviceGuard { token: token.clone(), accepted: accepted.clone() };
    let opts = crate::Options { adapters: vec!["native".to_owned()], admin: None, editor: None, remote: true };
    let app = crate::router_for(hub, Allowlist::for_remote(addr), stop_rx.clone(), opts)
        .layer(axum::middleware::from_fn_with_state(guard_state, device_guard));
    let mut shutdown = stop_rx;
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown.wait_for(|s| *s).await;
            })
            .await;
    });
    tracing::warn!(%addr, "taking events from phones on this network (token required); turn it off with `glint devices off`");
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Running { port, token, since: chrono::Utc::now().to_rfc3339(), accepted, stop });
    Ok(status())
}

/// Stops the listener; its token stops working. Returns whether it was running.
pub fn disable() -> bool {
    let old = STATE.lock().unwrap_or_else(|e| e.into_inner()).take();
    match old {
        Some(r) => {
            let _ = r.stop.send(true);
            tracing::info!(port = r.port, "stopped taking events from phones");
            true
        }
        None => false,
    }
}

#[derive(Clone)]
struct DeviceGuard {
    token: Arc<String>,
    accepted: Arc<AtomicU64>,
}

/// Events only, with `X-Glint: 1` and this listener's token.
async fn device_guard(State(g): State<DeviceGuard>, req: Request, next: Next) -> Response {
    if req.method() != Method::POST || req.uri().path() != "/v1/events" {
        return (StatusCode::FORBIDDEN, "glint: this address only takes events from phones; read them on 127.0.0.1").into_response();
    }
    let given = req.headers().get(TOKEN_HEADER).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !req.headers().contains_key(guard::HEADER) || !same(given.as_bytes(), g.token.as_bytes()) {
        return (StatusCode::UNAUTHORIZED, "glint: send `X-Glint: 1` and this session's `X-Glint-Token` (glint devices)").into_response();
    }
    let res = next.run(req).await;
    if res.status().is_success() {
        g.accepted.fetch_add(1, Ordering::Relaxed);
    }
    res
}

/// Compares in time that does not depend on where the first difference is.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// 128 random bits as hex, from the operating system.
pub(crate) fn new_token() -> String {
    let mut bytes = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes)).is_ok();
    if !filled {
        // No /dev/urandom (Windows): the standard library's per-process random hash keys.
        use std::hash::{BuildHasher, Hasher};
        for (i, chunk) in bytes.chunks_mut(8).enumerate() {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_usize(i);
            h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
            chunk.copy_from_slice(&h.finish().to_le_bytes()[..chunk.len()]);
        }
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The address this machine uses on its main network (no packet is sent).
fn lan_address() -> Option<IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_new_each_time() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
        assert!(same(a.as_bytes(), a.clone().as_bytes()) && !same(a.as_bytes(), b.as_bytes()) && !same(b"ab", b"abc"));
    }
}
