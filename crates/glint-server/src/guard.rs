use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Hosts and origins this server answers to.
#[derive(Clone, Debug)]
pub struct Allowlist {
    hosts: Arc<Vec<String>>,
    origins: Arc<Vec<String>>,
    /// The phones listener on every interface (`devices.rs`): a phone names
    /// this machine by whatever address its network gives it, so any IP literal or `*.local`
    /// name with this port is accepted as Host. Never set for the main listener.
    any_ip_port: Option<u16>,
}

impl Allowlist {
    pub fn for_addr(addr: SocketAddr) -> Self {
        let port = addr.port();
        // host.docker.internal is how containers reach the host (Docker Desktop, or
        // `host-gateway` on Linux). A web page cannot make a browser send it as Host.
        // 10.0.2.2 (Android emulator) and 10.0.3.2 (Genymotion) are the names an Android emulator
        // gives this machine's loopback; its requests arrive on 127.0.0.1 with that Host. Like
        // host.docker.internal, a page cannot use an IP literal for DNS rebinding.
        let mut hosts = vec![
            format!("127.0.0.1:{port}"),
            format!("localhost:{port}"),
            format!("[::1]:{port}"),
            format!("host.docker.internal:{port}"),
            format!("10.0.2.2:{port}"),
            format!("10.0.3.2:{port}"),
        ];
        if !addr.ip().is_loopback() && !addr.ip().is_unspecified() {
            hosts.push(addr.to_string());
        }
        let mut origins: Vec<String> = hosts
            .iter()
            .filter(|h| !h.starts_with("host.docker.internal") && !h.starts_with("10.0."))
            .map(|h| format!("http://{h}"))
            .collect();
        // The Tauri shell serves its own pages from `tauri://localhost` on macOS and Linux. Only
        // Windows and Android use `http(s)://tauri.localhost`; elsewhere that name is just another
        // host a local program could serve, so it gets no rights there.
        origins.push("tauri://localhost".to_owned());
        if cfg!(any(windows, target_os = "android")) {
            origins.extend(["http://tauri.localhost".to_owned(), "https://tauri.localhost".to_owned()]);
        }
        Self {
            hosts: Arc::new(hosts),
            origins: Arc::new(origins),
            any_ip_port: None,
        }
    }

    /// For the phones listener (`devices`, opt-in, token required). Bound to every interface, it
    /// also answers to any IP literal or `*.local` name with its port: phones on the same Wi-Fi
    /// reach this machine by its LAN address, which changes from network to network.
    pub fn for_remote(addr: SocketAddr) -> Self {
        let mut a = Self::for_addr(addr);
        if addr.ip().is_unspecified() {
            a.any_ip_port = Some(addr.port());
        }
        a
    }

    fn host_ok(&self, host: &str) -> bool {
        self.hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) || self.any_ip_port.is_some_and(|port| lan_host(host, port))
    }

    fn origin_ok(&self, origin: &str) -> bool {
        self.origins.iter().any(|o| o.eq_ignore_ascii_case(origin))
    }
}

/// `192.168.1.20:23601`, `[fe80::1]:23601` or `mac.local:23601`, with exactly this port.
fn lan_host(host: &str, port: u16) -> bool {
    let Some((name, p)) = host.rsplit_once(':') else { return false };
    if p.parse::<u16>().ok() != Some(port) {
        return false;
    }
    let bare = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')).unwrap_or(name);
    bare.parse::<std::net::IpAddr>().is_ok() || (name.len() > ".local".len() && name.to_ascii_lowercase().ends_with(".local") && !name.contains(['/', '@']))
}

/// A page served by a local development server: `http(s)://localhost`, `127.0.0.1`, `[::1]`,
/// `*.localhost` or `*.test`, any port. Only such pages may send events from a browser (the
/// browser script, `/v1/browser.js`); a page on the internet can never have such an origin.
pub fn dev_origin(origin: &str) -> bool {
    let Some((scheme, host)) = scheme_host(origin) else { return false };
    if matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost") || host.ends_with(".test") {
        return true;
    }
    let extra = BROWSER_ORIGINS.read().unwrap_or_else(|p| p.into_inner());
    extra.iter().any(|p| origin_pattern_matches(p, scheme, &host))
}

/// Origins of dev sites with their own names (`browser_origins` in the settings): `*.ddev.site`,
/// `https://*.local.example.com`, `site.local`. They get what `localhost` pages get.
static BROWSER_ORIGINS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// Replaces the extra browser origins (at start, and when the Settings page changes them).
pub fn set_browser_origins(patterns: Vec<String>) {
    *BROWSER_ORIGINS.write().unwrap_or_else(|p| p.into_inner()) = patterns;
}

/// Browser extensions that carry the browser script to pages (`extension_origins` in the
/// settings, ADR 0009): they may send events, and nothing else.
static EXTENSION_ORIGINS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// Replaces the accepted extension origins (at start, and when the Settings page changes them).
pub fn set_extension_origins(origins: Vec<String>) {
    *EXTENSION_ORIGINS.write().unwrap_or_else(|p| p.into_inner()) = origins;
}

/// One of the extensions in `extension_origins`: compared whole, ignoring case.
pub fn extension_origin(origin: &str) -> bool {
    EXTENSION_ORIGINS.read().unwrap_or_else(|p| p.into_inner()).iter().any(|o| o.trim().eq_ignore_ascii_case(origin))
}

/// `https://Site.example:8443` → `("https", "site.example")`; `[::1]` keeps its brackets.
fn scheme_host(origin: &str) -> Option<(&'static str, String)> {
    let (scheme, rest) = if let Some(r) = origin.strip_prefix("http://") {
        ("http", r)
    } else {
        ("https", origin.strip_prefix("https://")?)
    };
    let host = if let Some(v6) = rest.strip_prefix('[') { v6.split(']').next().map(|h| format!("[{h}]")).unwrap_or_default() } else { rest.split(':').next().unwrap_or("").to_ascii_lowercase() };
    Some((scheme, host)).filter(|(_, h)| !h.is_empty())
}

/// One `browser_origins` entry: an optional `http://` or `https://`, then a host name or
/// `*.` and a suffix (at least two labels, so `*.com` matches nothing); a port is ignored.
pub fn origin_pattern_matches(pattern: &str, scheme: &str, host: &str) -> bool {
    let p = pattern.trim().to_ascii_lowercase();
    let (want, rest) = match (p.strip_prefix("http://"), p.strip_prefix("https://")) {
        (Some(r), _) => (Some("http"), r.to_owned()),
        (_, Some(r)) => (Some("https"), r.to_owned()),
        _ => (None, p.clone()),
    };
    if want.is_some_and(|w| w != scheme) {
        return false;
    }
    let name = rest.split(['/', ':']).next().unwrap_or("");
    match name.strip_prefix("*.") {
        Some(suffix) => suffix.contains('.') && !suffix.contains('*') && host.len() > suffix.len() + 1 && host.ends_with(&format!(".{suffix}")),
        None => !name.is_empty() && !name.contains('*') && name == host,
    }
}


/// Whether the listener for containers and other machines serves this request: sending events,
/// waiting for the program's own pause (its id is known only to it), and the browser script.
pub fn ingest_allowed(method: &axum::http::Method, path: &str) -> bool {
    use axum::http::Method;
    let own_pause = path.strip_prefix("/v1/ctl/").is_some_and(|id| !id.is_empty() && !id.contains('/'));
    match *method {
        Method::POST => path == "/v1/events",
        Method::GET => own_pause || path == "/v1/browser.js",
        _ => false,
    }
}

pub async fn ingest_only(req: Request, next: Next) -> Response {
    if ingest_allowed(req.method(), req.uri().path()) {
        next.run(req).await
    } else {
        (StatusCode::FORBIDDEN, "glint: this address only takes events (remote_addr); read them on 127.0.0.1").into_response()
    }
}

/// The header Glint's own clients send (the window, the CLI, the desktop app): `X-Glint: 1`. A web
/// page cannot add it to a request to another origin without a CORS preflight, which this server
/// refuses, so a request that carries it was not forged by a page.
pub const HEADER: &str = "x-glint";

/// Routes anyone on this machine may call without `X-Glint`: sending events, waiting for one's own pause (its id is known only to the program), the browser script,
/// the window's page, and `/mcp`. Coding agents call `/mcp` with no way to add a header, and a
/// browser always sends `Origin` with a POST (Fetch standard), so a page cannot reach it unseen.
fn open_route(method: &axum::http::Method, path: &str) -> bool {
    use axum::http::Method;
    let own_pause = path.strip_prefix("/v1/ctl/").is_some_and(|id| !id.is_empty() && !id.contains('/'));
    match *method {
        Method::POST => matches!(path, "/v1/events" | "/mcp"),
        Method::GET | Method::HEAD => own_pause || matches!(path, "/" | "/gallery" | "/v1/browser.js" | "/mcp"),
        Method::DELETE => path == "/mcp",
        _ => false,
    }
}

/// What the guard decides for a request without an `Origin` header.
#[derive(Debug, PartialEq, Eq)]
enum NoOrigin {
    Serve,
    /// A browser says another site made it (`Sec-Fetch-Site: cross-site` or `same-site`): an
    /// `<img>`, `<script>` or `<link>` on someone's page.
    Foreign,
    /// No sign of who sent it, and no `X-Glint` header.
    NoHeader,
}

/// The OTLP paths every OpenTelemetry SDK posts to.
pub const OTLP_PATHS: [&str; 3] = ["/v1/traces", "/v1/logs", "/v1/metrics"];

/// An OpenTelemetry exporter cannot send `X-Glint` unless someone sets
/// `OTEL_EXPORTER_OTLP_HEADERS`, so OTLP is taken without it, but only when nothing about the
/// request could come from a browser (PROTOCOL.md §9): a POST to an OTLP path, from this machine,
/// with no `Origin` (checked before this) and no `Sec-Fetch-*` header (browsers add them to every
/// request, also `<form>` posts and `no-cors` fetches), and an OTLP content type
/// (`application/x-protobuf` or `application/json`; a page cannot send either cross-origin
/// without a preflight, which is refused).
fn otlp_from_a_program(method: &axum::http::Method, path: &str, headers: &axum::http::HeaderMap, peer: Option<std::net::IpAddr>) -> bool {
    if *method != axum::http::Method::POST || !OTLP_PATHS.contains(&path) || peer.is_some_and(|ip| !ip.is_loopback()) {
        return false;
    }
    if headers.keys().any(|k| k.as_str().starts_with("sec-fetch-")) {
        return false;
    }
    let ct = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let base = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(base.as_str(), "application/x-protobuf" | "application/protobuf" | "application/json")
}

fn without_origin(method: &axum::http::Method, path: &str, headers: &axum::http::HeaderMap, peer: Option<std::net::IpAddr>) -> NoOrigin {
    if open_route(method, path) || otlp_from_a_program(method, path, headers, peer) {
        return NoOrigin::Serve;
    }
    // A dev page on localhost:5173 is same-site with 127.0.0.1:23600's `localhost` name, so
    // same-site counts as foreign too. Only same-origin (the window itself) and none (typed in
    // the address bar) pass, and they still need the header below.
    let site = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()).unwrap_or("");
    if site.eq_ignore_ascii_case("cross-site") || site.eq_ignore_ascii_case("same-site") {
        return NoOrigin::Foreign;
    }
    if headers.contains_key(HEADER) {
        return NoOrigin::Serve;
    }
    NoOrigin::NoHeader
}

pub async fn check(State(allow): State<Allowlist>, req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok());
    if !host.is_some_and(|h| allow.host_ok(h)) {
        return (StatusCode::FORBIDDEN, "glint: unexpected Host header").into_response();
    }
    // The browser SDK is a public static file: any page may load it, also in CORS mode, which
    // cross-origin isolated pages (WordPress's block editor) need.
    if req.uri().path() == "/v1/browser.js" {
        let mut r = next.run(req).await;
        r.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, header::HeaderValue::from_static("*"));
        return r;
    }
    let Some(origin) = req.headers().get(header::ORIGIN).and_then(|o| o.to_str().ok()).map(str::to_owned) else {
        // No Origin: a program (curl, an SDK, the CLI, an agent), the window's own GETs, or a
        // page's `<img src>`. Programs that read or change anything send `X-Glint: 1`.
        // Known on the real listeners (`serve` records the peer); tests that call the router
        // directly have none.
        let peer = req.extensions().get::<axum::extract::ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
        return match without_origin(req.method(), req.uri().path(), req.headers(), peer) {
            NoOrigin::Serve => next.run(req).await,
            NoOrigin::Foreign => (StatusCode::FORBIDDEN, "glint: request from another site refused").into_response(),
            NoOrigin::NoHeader => (StatusCode::FORBIDDEN, "glint: send the header `X-Glint: 1` with requests other than sending events (docs/PROTOCOL.md §1)").into_response(),
        };
    };
    if allow.origin_ok(&origin) {
        return next.run(req).await;
    }
    // Pages of local dev servers may send events and wait for an answer to their own pause
    // (`GET /v1/ctl/{id}`, whose id only the page knows), and nothing else.
    let path = req.uri().path();
    let events = path == "/v1/events";
    let own_pause = req.method() == axum::http::Method::GET && path.starts_with("/v1/ctl/") && !path.ends_with("/resume") && path.len() > "/v1/ctl/".len();
    if own_pause && dev_origin(&origin) {
        let mut r = next.run(req).await;
        if let Ok(v) = header::HeaderValue::from_str(&origin) {
            r.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
        }
        return r;
    }
    if events && (dev_origin(&origin) || extension_origin(&origin)) {
        let cors = |mut r: Response| {
            let h = r.headers_mut();
            if let Ok(v) = header::HeaderValue::from_str(&origin) {
                h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
            }
            h.insert(header::VARY, header::HeaderValue::from_static("Origin"));
            r
        };
        if req.method() == axum::http::Method::OPTIONS {
            let mut r = StatusCode::NO_CONTENT.into_response();
            let h = r.headers_mut();
            h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, header::HeaderValue::from_static("POST"));
            h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, header::HeaderValue::from_static("content-type"));
            h.insert(header::ACCESS_CONTROL_MAX_AGE, header::HeaderValue::from_static("600"));
            // Chrome's Private Network Access asks before a page posts to 127.0.0.1.
            if req.headers().contains_key("access-control-request-private-network") {
                h.insert("access-control-allow-private-network", header::HeaderValue::from_static("true"));
            }
            return cors(r);
        }
        if req.method() == axum::http::Method::POST {
            return cors(next.run(req).await);
        }
    }
    if events && origin.contains("-extension://") {
        return (StatusCode::FORBIDDEN, format!("glint: extension {origin} not allowed; add it to extension_origins in Settings or ~/.glint/config.toml")).into_response();
    }
    if events {
        return (StatusCode::FORBIDDEN, format!("glint: origin {origin} not allowed; add it to browser_origins in Settings or ~/.glint/config.toml")).into_response();
    }
    (StatusCode::FORBIDDEN, "glint: origin not allowed").into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_hosts_and_origins() {
        let a = Allowlist::for_addr("127.0.0.1:23600".parse().unwrap());
        assert!(a.host_ok("127.0.0.1:23600") && a.host_ok("localhost:23600") && a.host_ok("LOCALHOST:23600"));
        assert!(!a.host_ok("evil.example:23600") && !a.host_ok("127.0.0.1:80"));
        assert!(a.origin_ok("http://localhost:23600") && a.origin_ok("tauri://localhost"));
        assert!(!a.origin_ok("https://evil.example") && !a.origin_ok("null"));
    }

    #[test]
    fn tauri_localhost_only_where_tauri_uses_it() {
        let a = Allowlist::for_addr("127.0.0.1:23600".parse().unwrap());
        let windows_like = cfg!(any(windows, target_os = "android"));
        assert_eq!(a.origin_ok("http://tauri.localhost"), windows_like);
        assert_eq!(a.origin_ok("https://tauri.localhost"), windows_like);
        assert!(a.origin_ok("tauri://localhost"));
    }

    #[test]
    fn requests_without_origin_need_the_header() {
        use axum::http::{HeaderMap, HeaderValue, Method};
        let none = HeaderMap::new();
        let mut glint = HeaderMap::new();
        glint.insert(HEADER, HeaderValue::from_static("1"));
        let mut img = HeaderMap::new();
        img.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        let mut img_same_site = HeaderMap::new();
        img_same_site.insert("sec-fetch-site", HeaderValue::from_static("same-site"));
        let mut forged = img.clone();
        forged.insert(HEADER, HeaderValue::from_static("1"));

        // Open to every program: events, the own pause, the page (and its gallery), the browser script, MCP.
        for (m, p) in [
            (Method::POST, "/v1/events"), (Method::GET, "/v1/ctl/p-42"), (Method::GET, "/"), (Method::GET, "/gallery"), (Method::POST, "/mcp"),
            (Method::GET, "/v1/browser.js"),
        ] {
            assert_eq!(without_origin(&m, p, &none, None), NoOrigin::Serve, "{m} {p}");
            assert_eq!(without_origin(&m, p, &img, None), NoOrigin::Serve, "{m} {p}");
        }
        // Everything else: the header, and never from another site.
        for (m, p) in [
            (Method::GET, "/v1/setup"), (Method::POST, "/v1/setup"), (Method::GET, "/v1/events"), (Method::GET, "/v1/info"),
            (Method::GET, "/v1/settings"), (Method::PUT, "/v1/settings"), (Method::POST, "/v1/data/clear"), (Method::GET, "/v1/source"),
            (Method::POST, "/v1/open"), (Method::POST, "/v1/ctl/p-42/resume"), (Method::GET, "/v1/ctl"), (Method::GET, "/v1/stream"),
            (Method::POST, "/v1/hooks/claude-code"), (Method::POST, "/v1/report"), (Method::GET, "/v1/ctl/"),
            (Method::POST, "/v1/replay"), (Method::GET, "/v1/replay"), (Method::GET, "/v1/testgen"),
        ] {
            assert_eq!(without_origin(&m, p, &none, None), NoOrigin::NoHeader, "{m} {p}");
            assert_eq!(without_origin(&m, p, &glint, None), NoOrigin::Serve, "{m} {p}");
            assert_eq!(without_origin(&m, p, &img, None), NoOrigin::Foreign, "{m} {p}");
            assert_eq!(without_origin(&m, p, &img_same_site, None), NoOrigin::Foreign, "{m} {p}");
            assert_eq!(without_origin(&m, p, &forged, None), NoOrigin::Foreign, "{m} {p}");
        }
    }

    #[test]
    fn otlp_without_the_header_only_from_a_program_on_this_machine() {
        use axum::http::{HeaderMap, HeaderValue, Method};
        let with = |pairs: &[(&'static str, &'static str)]| {
            let mut h = HeaderMap::new();
            for (k, v) in pairs {
                h.insert(*k, HeaderValue::from_static(v));
            }
            h
        };
        let loopback = Some("127.0.0.1".parse().unwrap());
        let protobuf = with(&[("content-type", "application/x-protobuf")]);
        let json = with(&[("content-type", "application/json; charset=utf-8")]);
        for p in OTLP_PATHS {
            assert_eq!(without_origin(&Method::POST, p, &protobuf, loopback), NoOrigin::Serve, "{p}");
            assert_eq!(without_origin(&Method::POST, p, &json, None), NoOrigin::Serve, "{p}");
            // From another machine (a listener bound beyond loopback), a browser, or not OTLP: the header.
            assert_eq!(without_origin(&Method::POST, p, &protobuf, Some("192.168.1.20".parse().unwrap())), NoOrigin::NoHeader, "{p}");
            for browserish in [
                with(&[("content-type", "application/x-protobuf"), ("sec-fetch-mode", "no-cors")]),
                with(&[("content-type", "application/json"), ("sec-fetch-site", "same-origin")]),
                with(&[("content-type", "text/plain")]),
                with(&[("content-type", "application/x-www-form-urlencoded")]),
                HeaderMap::new(),
            ] {
                assert_ne!(without_origin(&Method::POST, p, &browserish, loopback), NoOrigin::Serve, "{p} {browserish:?}");
            }
            assert_eq!(without_origin(&Method::GET, p, &protobuf, loopback), NoOrigin::NoHeader, "{p}");
        }
        // The header still works from anywhere the listener answers, never from another site.
        let glint = with(&[("x-glint", "1"), ("content-type", "text/plain")]);
        assert_eq!(without_origin(&Method::POST, "/v1/traces", &glint, None), NoOrigin::Serve);
    }

    #[test]
    fn remote_listener_takes_events_only() {
        use axum::http::Method;
        assert!(ingest_allowed(&Method::POST, "/v1/events"));
        assert!(ingest_allowed(&Method::GET, "/v1/ctl/01ABC"));
        assert!(ingest_allowed(&Method::GET, "/v1/browser.js"));
        for (m, p) in [
            (Method::GET, "/v1/events"), (Method::GET, "/"), (Method::GET, "/v1/info"), (Method::GET, "/v1/ctl"),
            (Method::POST, "/v1/ctl/01ABC/resume"), (Method::GET, "/v1/ctl/"), (Method::POST, "/mcp"),
            (Method::GET, "/v1/settings"), (Method::POST, "/v1/open"), (Method::GET, "/v1/source"), (Method::POST, "/v1/replay"),
        ] {
            assert!(!ingest_allowed(&m, p), "{m} {p}");
        }
        let a = Allowlist::for_addr("172.17.0.1:23600".parse().unwrap());
        assert!(a.host_ok("host.docker.internal:23600") && a.host_ok("172.17.0.1:23600"));
    }

    #[test]
    fn android_emulator_names_this_machine_10_0_2_2() {
        let a = Allowlist::for_addr("127.0.0.1:23600".parse().unwrap());
        assert!(a.host_ok("10.0.2.2:23600") && a.host_ok("10.0.3.2:23600"));
        assert!(!a.host_ok("10.0.2.2:80") && !a.host_ok("10.0.2.3:23600") && !a.host_ok("192.168.1.20:23600"));
        // Not an origin: a page cannot claim one of them.
        assert!(!a.origin_ok("http://10.0.2.2:23600"));
    }

    #[test]
    fn remote_listener_on_every_interface_takes_lan_names() {
        let any = Allowlist::for_remote("0.0.0.0:23601".parse().unwrap());
        for ok in ["192.168.1.20:23601", "10.0.0.7:23601", "[fe80::1]:23601", "Stepans-Mac.local:23601", "127.0.0.1:23601"] {
            assert!(any.host_ok(ok), "{ok}");
        }
        for no in ["192.168.1.20:23600", "evil.example:23601", "192.168.1.20", ".local:23601", "rebind.example.local.evil.com:23601", "a@b.local:23601"] {
            assert!(!any.host_ok(no), "{no}");
        }
        // On one address, and the main listener, stay as strict as before.
        let one = Allowlist::for_remote("192.168.1.20:23601".parse().unwrap());
        assert!(one.host_ok("192.168.1.20:23601") && !one.host_ok("192.168.1.21:23601"));
        let main = Allowlist::for_addr("127.0.0.1:23600".parse().unwrap());
        assert!(!main.host_ok("192.168.1.20:23600") && !main.host_ok("mac.local:23600"));
    }

    #[test]
    fn dev_origins() {
        for ok in ["http://localhost:5173", "http://127.0.0.1:3000", "https://shop.test", "http://app.localhost:8080", "http://[::1]:5173"] {
            assert!(dev_origin(ok), "{ok}");
        }
        for no in ["https://evil.com", "http://localhost.evil.com", "http://127.0.0.1.nip.io", "null", "file://", "https://test"] {
            assert!(!dev_origin(no), "{no}");
        }
    }

    #[test]
    fn browser_origin_patterns() {
        let m = origin_pattern_matches;
        assert!(m("https://*.local.example.com", "https", "site.local.example.com"));
        assert!(!m("https://*.local.example.com", "http", "site.local.example.com"), "scheme given, scheme checked");
        assert!(!m("*.local.example.com", "https", "local.example.com"), "the suffix itself is not a subdomain");
        assert!(!m("*.local.example.com", "https", "evil-local.example.com"));
        assert!(m("*.ddev.site", "http", "shop.ddev.site") && m("*.ddev.site:8443", "https", "shop.ddev.site"));
        assert!(m("site.local", "https", "site.local") && !m("site.local", "https", "x.site.local"));
        assert!(!m("*.com", "https", "evil.com") && !m("*", "https", "evil.com") && !m("", "https", ""));
    }
}
