//! The local web server (axum): the Dioxus LiveView UI (same UI in the desktop window and in a browser),
//! static assets, mod uploads (drag & drop) and a small JSON status API.
//!
//! Every request needs the access token: `?token=…` once (it becomes a cookie) or the `hyve_token`
//! cookie. The token is in settings.json and printed in headless mode.
//!
//! Every response carries security headers (no framing → no clickjacking, no MIME sniffing, no
//! Referer, so the one-time `?token=` URL can't leak to a site a page links to). An address that
//! sends 20 wrong tokens within 10 minutes is answered with 429 until the window ends (except loopback,
//! the desktop window's own connection). Behind a reverse proxy on the same computer (AutoNode, nginx…) the
//! visitor's address comes from `X-Real-IP` / `X-Forwarded-For`, and HTTPS from `X-Forwarded-Proto`.

use axum::{
    Router,
    extract::{DefaultBodyLimit, Multipart, Path, Query, Request, State, WebSocketUpgrade},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use dioxus_liveview::LiveViewPool;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use crate::state::{Shared, VERSION};

const COOKIE: &str = "hyve_token";
const STYLE: &str = include_str!("../assets/style.css");
const APP_JS: &str = include_str!("../assets/app.js");
const LOGO: &str = include_str!("../assets/logo.svg");

#[derive(Clone)]
struct Web {
    state: Shared,
    pool: LiveViewPool,
}

pub fn router(state: Shared) -> Router {
    let web = Web { state, pool: LiveViewPool::new() };
    Router::new()
        .route("/", get(index))
        .route("/ws", get(ws))
        .route("/api/status", get(status))
        .route("/api/instances/{id}/mods", post(upload_mods).layer(DefaultBodyLimit::max(1024 * 1024 * 1024)))
        .route_layer(middleware::from_fn_with_state(web.clone(), auth))
        // public: assets (no secrets in them) and the token prompt
        .route("/assets/style.css", get(|| async { ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], STYLE) }))
        .route("/assets/app.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], APP_JS) }))
        .route("/assets/logo.svg", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], LOGO) }))
        .route("/favicon.ico", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], LOGO) }))
        .layer(middleware::from_fn(security_headers))
        .with_state(web)
}

/// Headers for every response. LiveView's glue is an inline script, so `script-src` isn't
/// restricted; framing, plugins, `<base>` and foreign form targets are.
async fn security_headers(req: Request, next: Next) -> Response {
    let html = req.uri().path() == "/";
    let mut resp = next.run(req).await;
    let no_store = html || resp.status() == StatusCode::UNAUTHORIZED;
    let h = resp.headers_mut();
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("frame-ancestors 'none'; object-src 'none'; base-uri 'none'; form-action 'self'"),
    );
    if no_store {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    resp
}

const FAIL_WINDOW: Duration = Duration::from_secs(600);
const FAIL_LIMIT: u32 = 20;

/// Wrong-token counts per client address (only ever grows to the number of addresses that guessed).
fn failures() -> &'static parking_lot::Mutex<HashMap<IpAddr, (u32, Instant)>> {
    static F: std::sync::OnceLock<parking_lot::Mutex<HashMap<IpAddr, (u32, Instant)>>> = std::sync::OnceLock::new();
    F.get_or_init(Default::default)
}

/// Loopback is never blocked: it's the desktop window's own connection, and any local program could
/// otherwise lock it out by guessing on purpose.
fn blocked(ip: IpAddr) -> bool {
    if ip.is_loopback() {
        return false;
    }
    let f = failures().lock();
    f.get(&ip).is_some_and(|(n, since)| *n >= FAIL_LIMIT && since.elapsed() < FAIL_WINDOW)
}

fn record_failure(ip: IpAddr) {
    let mut f = failures().lock();
    if f.len() > 10_000 {
        f.retain(|_, (_, since)| since.elapsed() < FAIL_WINDOW);
    }
    let e = f.entry(ip).or_insert((0, Instant::now()));
    if e.1.elapsed() >= FAIL_WINDOW {
        *e = (0, Instant::now());
    }
    e.0 += 1;
}

fn client_ip(req: &Request) -> Option<IpAddr> {
    let peer = req.extensions().get::<axum::extract::ConnectInfo<SocketAddr>>().map(|c| c.0.ip())?;
    Some(if peer.is_loopback() { forwarded_ip(req.headers()).unwrap_or(peer) } else { peer })
}

/// The visitor's address a reverse proxy on this computer (AutoNode, nginx, Caddy…) passes on: `X-Real-IP`,
/// else the last `X-Forwarded-For` entry (the one the proxy added). Only believed from a loopback peer,
/// so a visitor connecting directly can't pick the address its guesses count against. Without this every
/// proxied visitor would look like loopback, which is never locked out.
fn forwarded_ip(headers: &HeaderMap) -> Option<IpAddr> {
    let real = headers.get("x-real-ip").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
    real.or_else(|| {
        let xff = headers.get_all("x-forwarded-for").iter().filter_map(|v| v.to_str().ok()).next_back()?;
        xff.rsplit(',').next()?.trim().parse().ok()
    })
}

/// The page was opened over HTTPS through a reverse proxy on this computer (so the cookie can be `Secure`).
fn proxied_https(req: &Request) -> bool {
    let peer_local = req.extensions().get::<axum::extract::ConnectInfo<SocketAddr>>().is_some_and(|c| c.0.ip().is_loopback());
    peer_local && req.headers().get("x-forwarded-proto").and_then(|v| v.to_str().ok()).is_some_and(|p| p.trim().eq_ignore_ascii_case("https"))
}

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == COOKIE).then(|| v.to_string())
    })
}

/// Constant-time comparison (the token is a secret).
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// WebSocket and API calls must come from our own page (no cross-site requests).
fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return true };
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default();
    origin.split_once("://").map(|(_, h)| h) == Some(host)
}

async fn auth(State(web): State<Web>, Query(q): Query<HashMap<String, String>>, req: Request, next: Next) -> Response {
    let ip = client_ip(&req);
    if ip.is_some_and(blocked) {
        return (StatusCode::TOO_MANY_REQUESTS, "too many wrong access links; try again in a few minutes").into_response();
    }
    let token = web.state.settings.read().web_token.clone();
    if let Some(t) = q.get("token")
        && same(t, &token)
    {
        // remember it in a cookie and drop it from the address bar (a `//host` path would leave the site)
        let path = req.uri().path();
        let mut resp = Redirect::to(if path.starts_with("//") || path.contains('\\') { "/" } else { path }).into_response();
        let secure = if proxied_https(&req) { "; Secure" } else { "" };
        let cookie = format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000{secure}");
        resp.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&cookie).unwrap());
        return resp;
    }
    let cookie = cookie_token(req.headers());
    let ok = cookie.as_deref().is_some_and(|c| same(c, &token));
    if !ok {
        // only actual guesses count: a first visit without any token isn't one
        if (q.contains_key("token") || cookie.is_some())
            && let Some(ip) = ip
        {
            record_failure(ip);
        }
        return (StatusCode::UNAUTHORIZED, Html(locked_page())).into_response();
    }
    if !same_origin(req.headers()) {
        return (StatusCode::FORBIDDEN, "cross-origin request refused").into_response();
    }
    next.run(req).await
}

fn locked_page() -> String {
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Hyve</title><link rel="icon" href="/assets/logo.svg"><link rel="stylesheet" href="/assets/style.css"></head>
<body class="locked"><main class="lock-card glass"><img src="/assets/logo.svg" width="64" alt="">
<h1>Hyve</h1><p>This page needs its access link.</p>
<p class="muted">Open the address Hyve printed when it started (it ends in <code>?token=…</code>), or run
<code>hyve --print-url</code> on the server.</p><p class="muted small">v{VERSION} · Made by Akulav</p></main></body></html>"#
    )
}

async fn index() -> impl IntoResponse {
    let glue = dioxus_liveview::interpreter_glue("/ws");
    Html(format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Hyve</title><link rel="icon" href="/assets/logo.svg"><link rel="stylesheet" href="/assets/style.css"></head>
<body><div id="main"><div class="boot"><img src="/assets/logo.svg" width="72" alt=""><p>Connecting…</p></div></div>
<div id="conn-lost">Connection lost - reconnecting…</div>
<script src="/assets/app.js"></script>
{glue}
</body></html>"#
    ))
}

async fn ws(State(web): State<Web>, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let state = web.state.clone();
    let pool = web.pool.clone();
    upgrade.on_upgrade(move |socket| async move {
        let _ = pool
            .launch_virtualdom(dioxus_liveview::axum_socket(socket), move || {
                dioxus::prelude::VirtualDom::new(crate::ui::App).with_root_context(crate::ui::Ctx(state))
            })
            .await;
    })
}

async fn upload_mods(State(web): State<Web>, Path(id): Path<String>, mut form: Multipart) -> Response {
    let state = web.state.clone();
    let mut saved = Vec::new();
    let mut errors = Vec::new();
    loop {
        match form.next_field().await {
            Ok(Some(field)) => {
                let name = field.file_name().unwrap_or_default().to_string();
                match field.bytes().await {
                    Ok(bytes) => {
                        let (st, i, n) = (state.clone(), id.clone(), name.clone());
                        match tokio::task::spawn_blocking(move || crate::instance::add_mod(&st, &i, &n, &bytes)).await {
                            Ok(Ok(n)) => saved.push(n),
                            Ok(Err(e)) => errors.push(format!("{e:#}")),
                            Err(e) => errors.push(e.to_string()),
                        }
                    }
                    Err(e) => errors.push(format!("{name}: {e}")),
                }
            }
            Ok(None) => break,
            Err(e) => {
                errors.push(e.to_string());
                break;
            }
        }
    }
    if !saved.is_empty() {
        state.system_log(&id, format!("Mods added: {}", saved.join(", ")));
    }
    let code = if errors.is_empty() { StatusCode::OK } else { StatusCode::BAD_REQUEST };
    (code, axum::Json(serde_json::json!({ "saved": saved, "errors": errors }))).into_response()
}

async fn status(State(web): State<Web>) -> impl IntoResponse {
    let st = &web.state;
    let instances: Vec<serde_json::Value> = st
        .instances
        .read()
        .iter()
        .map(|i| {
            let rt = st.runtimes.read();
            let r = rt.get(&i.id);
            serde_json::json!({
                "id": i.id, "name": i.name, "game": i.game, "version": i.version, "loader": i.loader, "loader_version": i.loader_version, "port": i.port,
                "status": r.map(|r| r.status).unwrap_or_default(),
                "players": r.map(|r| r.players.iter().cloned().collect::<Vec<_>>()).unwrap_or_default(),
                "cpu": r.map(|r| r.cpu).unwrap_or(0.0),
                "ram_mb": r.map(|r| r.ram_mb).unwrap_or(0),
                "uptime_ms": r.and_then(|r| r.started_at).map(|s| crate::state::now_ms() - s),
            })
        })
        .collect();
    let host = st.host.read().clone();
    axum::Json(serde_json::json!({
        "app": "Hyve", "version": VERSION,
        "host": { "cpu": host.cpu, "ram_used_mb": host.ram_used_mb, "ram_total_mb": host.ram_total_mb },
        "instances": instances,
    }))
}

/// Binds the web server: `port`, or the next free one. Returns the bound address.
pub async fn serve(state: Shared, host: std::net::IpAddr, port: u16) -> anyhow::Result<SocketAddr> {
    let mut last_err = None;
    for p in port..port.saturating_add(20) {
        match tokio::net::TcpListener::bind((host, p)).await {
            Ok(listener) => {
                let addr = listener.local_addr()?;
                let app = router(state.clone());
                state.rt.spawn(async move {
                    if let Err(e) = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await {
                        crate::logln(&format!("[web] server stopped: {e}"));
                    }
                });
                return Ok(addr);
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(anyhow::anyhow!("no free port from {port}: {}", last_err.map(|e| e.to_string()).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req_from(peer: &str, headers: &[(&'static str, &'static str)]) -> Request {
        let mut r = Request::new(axum::body::Body::empty());
        for (k, v) in headers {
            r.headers_mut().append(*k, HeaderValue::from_static(v));
        }
        r.extensions_mut().insert(axum::extract::ConnectInfo::<SocketAddr>(peer.parse().unwrap()));
        r
    }

    #[test]
    fn proxied_visitors_are_told_apart() {
        let ip = |s: &str| Some(s.parse::<IpAddr>().unwrap());
        // AutoNode / nginx on this computer pass the visitor on
        assert_eq!(client_ip(&req_from("127.0.0.1:5000", &[("x-real-ip", "203.0.113.7")])), ip("203.0.113.7"));
        assert_eq!(
            client_ip(&req_from("127.0.0.1:5000", &[("x-forwarded-for", "10.9.9.9, 198.51.100.2")])),
            ip("198.51.100.2"),
            "the proxy's own (last) entry counts, not what the visitor claimed"
        );
        // the desktop window: loopback, no proxy headers
        assert_eq!(client_ip(&req_from("127.0.0.1:5000", &[])), ip("127.0.0.1"));
        // a direct visitor can't choose its address
        assert_eq!(client_ip(&req_from("192.0.2.4:5000", &[("x-real-ip", "127.0.0.1")])), ip("192.0.2.4"));
        assert!(proxied_https(&req_from("127.0.0.1:5000", &[("x-forwarded-proto", "https")])));
        assert!(!proxied_https(&req_from("192.0.2.4:5000", &[("x-forwarded-proto", "https")])));
        assert!(!proxied_https(&req_from("127.0.0.1:5000", &[("x-forwarded-proto", "http")])));
    }

    #[test]
    fn reads_cookie_and_checks_origin() {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("a=1; hyve_token=abc; b=2"));
        assert_eq!(cookie_token(&h).as_deref(), Some("abc"));
        h.insert(header::HOST, HeaderValue::from_static("127.0.0.1:7520"));
        assert!(same_origin(&h));
        h.insert(header::ORIGIN, HeaderValue::from_static("http://127.0.0.1:7520"));
        assert!(same_origin(&h));
        h.insert(header::ORIGIN, HeaderValue::from_static("http://evil.example"));
        assert!(!same_origin(&h));
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }

    #[test]
    fn repeated_wrong_tokens_block_that_address_only() {
        let ip: IpAddr = "203.0.113.77".parse().unwrap();
        let other: IpAddr = "203.0.113.78".parse().unwrap();
        for _ in 0..FAIL_LIMIT - 1 {
            record_failure(ip);
        }
        assert!(!blocked(ip));
        record_failure(ip);
        assert!(blocked(ip));
        assert!(!blocked(other));
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        for _ in 0..FAIL_LIMIT * 2 {
            record_failure(local);
        }
        assert!(!blocked(local), "the desktop window's loopback connection is never locked out");
    }
}
