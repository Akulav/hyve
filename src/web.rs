//! The local web server (axum): the Dioxus LiveView UI (same UI in the desktop window and in a browser),
//! static assets, mod uploads (drag & drop) and a small JSON status API.
//!
//! Signing in: a password (`auth`), then a session cookie. The very first visitor picks the password with
//! the one-time setup code Hyve prints in its log. The desktop window uses its private `?token=` link
//! instead, which is only honoured from this computer.
//!
//! Every response carries security headers (no framing → no clickjacking, no MIME sniffing, no
//! Referer to other sites). An address that gets the password, setup code or private link wrong 20 times within 10 minutes
//! is answered with 429 until the window ends (except loopback, the desktop window's own connection).
//! Behind a reverse proxy on the same computer (AutoNode, nginx…) the visitor's address comes from
//! `X-Real-IP` / `X-Forwarded-For`, and HTTPS from `X-Forwarded-Proto`.

use axum::{
    Form, Router,
    extract::{ConnectInfo, DefaultBodyLimit, Multipart, Path, Query, Request, State, WebSocketUpgrade},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use dioxus_liveview::LiveViewPool;
use tower_http::compression::CompressionLayer;
use serde::Deserialize;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use crate::auth;
use crate::state::{Shared, VERSION};

const COOKIE: &str = "hyve_session";
const STYLE: &str = include_str!("../assets/style.css");
const APP_JS: &str = include_str!("../assets/app.js");
const LOGO: &str = include_str!("../assets/logo.svg");
const FONT_GEIST: &[u8] = include_bytes!("../assets/fonts/geist.woff2");
const FONT_GEIST_EXT: &[u8] = include_bytes!("../assets/fonts/geist-ext.woff2");
const FONT_GEIST_MONO: &[u8] = include_bytes!("../assets/fonts/geist-mono.woff2");

#[derive(Clone)]
struct Web {
    state: Shared,
    pool: LiveViewPool,
}

pub fn router(state: Shared) -> Router {
    let web = Web { state, pool: LiveViewPool::new() };
    Router::new()
        .route("/", get(index).layer(CompressionLayer::new()))
        .route("/ws", get(ws))
        .route("/api/status", get(status))
        .route("/api/instances/{id}/mods", post(upload_mods).layer(DefaultBodyLimit::max(1024 * 1024 * 1024)))
        .route("/api/instances/{id}/backups/import", post(import_chunk).layer(DefaultBodyLimit::max(IMPORT_CHUNK_MAX)))
        .route_layer(middleware::from_fn_with_state(web.clone(), require_session))
        // public: signing in, assets (no secrets in them)
        .route("/login", post(login))
        .route("/setup", post(setup))
        .route("/logout", post(logout))
        .route("/assets/style.css", get(|h: HeaderMap| async move { asset(&h, "text/css; charset=utf-8", STYLE.as_bytes()) }).layer(CompressionLayer::new()))
        .route("/assets/app.js", get(|h: HeaderMap| async move { asset(&h, "text/javascript; charset=utf-8", APP_JS.as_bytes()) }).layer(CompressionLayer::new()))
        .route("/assets/logo.svg", get(|h: HeaderMap| async move { asset(&h, "image/svg+xml", LOGO.as_bytes()) }))
        .route("/favicon.ico", get(|h: HeaderMap| async move { asset(&h, "image/svg+xml", LOGO.as_bytes()) }))
        .route("/assets/fonts/geist.woff2", get(|h: HeaderMap| async move { asset(&h, "font/woff2", FONT_GEIST) }))
        .route("/assets/fonts/geist-ext.woff2", get(|h: HeaderMap| async move { asset(&h, "font/woff2", FONT_GEIST_EXT) }))
        .route("/assets/fonts/geist-mono.woff2", get(|h: HeaderMap| async move { asset(&h, "font/woff2", FONT_GEIST_MONO) }))
        .layer(middleware::from_fn(security_headers))
        .with_state(web)
}

/// Assets are built into the program. `no-cache` makes browsers and proxies (Cloudflare caches `.js` / `.css`
/// for hours by default) ask again, so an update's new script is used at once; the pages also link them with
/// `?v=<version>`, which gets past copies cached before this header existed. Asking again is cheap: the ETag
/// (a hash of the content) answers an unchanged file with 304 and no body.
fn asset(headers: &HeaderMap, content_type: &'static str, body: &'static [u8]) -> Response {
    // the assets never change while Hyve runs: hash each once
    static ETAGS: std::sync::OnceLock<parking_lot::Mutex<HashMap<usize, String>>> = std::sync::OnceLock::new();
    let etag = ETAGS
        .get_or_init(Default::default)
        .lock()
        .entry(body.as_ptr() as usize)
        .or_insert_with(|| {
            use sha2::Digest;
            let digest = sha2::Sha256::digest(body);
            format!("\"{}\"", digest.iter().take(10).map(|b| format!("{b:02x}")).collect::<String>())
        })
        .clone();
    let fresh = headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|t| t.trim().trim_start_matches("W/") == etag));
    let etag = HeaderValue::from_str(&etag).unwrap();
    let cache = (header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if fresh {
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag), cache]).into_response();
    }
    ([(header::CONTENT_TYPE, HeaderValue::from_static(content_type)), (header::ETAG, etag), cache], body).into_response()
}

/// Headers for every response. LiveView's glue is an inline script that runs `new Function`, so scripts
/// stay limited to this site but may be inline / eval'd; connections, images, framing, plugins, `<base>`
/// and foreign form targets are locked down.
async fn security_headers(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let no_store = matches!(path, "/" | "/login" | "/setup" | "/logout");
    let https = peer_of(&req).is_some_and(|p| proxied_https(p, req.headers()));
    let mut resp = next.run(req).await;
    let no_store = no_store || resp.status() == StatusCode::UNAUTHORIZED;
    let h = resp.headers_mut();
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    // `same-origin`, not `no-referrer`: with that, browsers send `Origin: null` on our own form posts
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; object-src 'none'; base-uri 'none'; form-action 'self'",
        ),
    );
    h.insert("cross-origin-opener-policy", HeaderValue::from_static("same-origin"));
    h.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    h.insert("permissions-policy", HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=(), usb=()"));
    if https {
        h.insert(header::STRICT_TRANSPORT_SECURITY, HeaderValue::from_static("max-age=31536000"));
    }
    if no_store {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    resp
}

const FAIL_WINDOW: Duration = Duration::from_secs(600);
const FAIL_LIMIT: u32 = 20;

/// Wrong-guess counts per client address (only ever grows to the number of addresses that guessed).
fn failures() -> &'static parking_lot::Mutex<HashMap<IpAddr, (u32, Instant)>> {
    static F: std::sync::OnceLock<parking_lot::Mutex<HashMap<IpAddr, (u32, Instant)>>> = std::sync::OnceLock::new();
    F.get_or_init(Default::default)
}

/// Loopback is never blocked: it's the desktop window's own connection, and any local program could
/// otherwise lock it out by guessing on purpose. (`visitor` only reports loopback for a page opened by a
/// local name: a foreign site re-pointing its name at 127.0.0.1 - DNS rebinding - is counted like anyone.)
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

fn peer_of(req: &Request) -> Option<IpAddr> {
    req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip())
}

/// Who is asking: the peer, or for a reverse proxy on this computer the visitor it passes on.
fn visitor(peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    if !peer.is_loopback() {
        return peer;
    }
    if let Some(ip) = forwarded_ip(headers) {
        return ip;
    }
    if local_host(headers) {
        peer
    } else {
        // a loopback connection for a foreign name (DNS rebinding, or a proxy that passes no address):
        // not the desktop window, so its wrong guesses count (against a stand-in address)
        IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)
    }
}

/// The page was asked for by a name of this computer (`localhost`, `127.0.0.1`, `[::1]`), or without a Host.
fn local_host(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else { return true };
    let name = if host.starts_with('[') { host.split(']').next().map(|h| &h[1..]).unwrap_or(host) } else { host.rsplit_once(':').map_or(host, |(h, _)| h) };
    name.eq_ignore_ascii_case("localhost") || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn client_ip(req: &Request) -> Option<IpAddr> {
    peer_of(req).map(|p| visitor(p, req.headers()))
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
fn proxied_https(peer: IpAddr, headers: &HeaderMap) -> bool {
    peer.is_loopback() && headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).is_some_and(|p| p.trim().eq_ignore_ascii_case("https"))
}

fn cookie_value(headers: &HeaderMap) -> Option<String> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == COOKIE).then(|| v.to_string())
    })
}

/// WebSocket, API calls and forms must come from our own page (no cross-site requests).
fn same_origin(headers: &HeaderMap) -> bool {
    // browsers say where a request comes from: anything but our own page (or a typed address) is refused
    // (opening the panel from a link elsewhere is a navigation, which is fine; a form posted from elsewhere
    // still carries a foreign Origin below)
    let fetch = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if fetch("sec-fetch-mode") != Some("navigate") && fetch("sec-fetch-site").is_some_and(|v| !matches!(v, "same-origin" | "none")) {
        return false;
    }
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return true };
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default();
    origin.split_once("://").map(|(_, h)| h) == Some(host)
}

/// A redirect that starts a session.
fn signed_in(to: &str, id: &str, local: bool, secure: bool) -> Response {
    let days = if local { 365 } else { 30 };
    let secure = if secure { "; Secure" } else { "" };
    let cookie = format!("{COOKIE}={id}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{secure}", days * 86400);
    let mut resp = Redirect::to(to).into_response();
    resp.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&cookie).unwrap());
    resp
}

fn too_many() -> Response {
    (StatusCode::TOO_MANY_REQUESTS, Html(gate_page(Gate::Blocked, None))).into_response()
}

async fn require_session(State(web): State<Web>, Query(q): Query<HashMap<String, String>>, req: Request, next: Next) -> Response {
    let st = &web.state;
    let ip = client_ip(&req);
    if ip.is_some_and(blocked) {
        return too_many();
    }
    if let Some(t) = q.get("token") {
        // the desktop window's private link: only from this computer (not through a proxy)
        let token = st.settings.read().web_token.clone();
        if ip.is_some_and(|i| i.is_loopback()) && auth::same(t, &token) {
            let id = auth::new_session(st, true);
            let path = req.uri().path();
            let to = if path.starts_with("//") || path.contains('\\') { "/" } else { path };
            return signed_in(to, &id, true, false);
        }
        if let Some(ip) = ip {
            record_failure(ip);
        }
    }
    let signed = cookie_value(req.headers()).is_some_and(|c| auth::session_valid(st, &c));
    if !signed {
        if req.uri().path() == "/" {
            return (StatusCode::UNAUTHORIZED, Html(gate_page(gate_for(st), None))).into_response();
        }
        return (StatusCode::UNAUTHORIZED, "sign in first").into_response();
    }
    if !same_origin(req.headers()) {
        return (StatusCode::FORBIDDEN, "cross-origin request refused").into_response();
    }
    next.run(req).await
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Gate {
    SignIn,
    Setup,
    Blocked,
}

fn gate_for(st: &Shared) -> Gate {
    if auth::has_password(st) { Gate::SignIn } else { Gate::Setup }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The sign-in, first-run and "too many tries" pages (plain HTML forms, no script).
fn gate_page(gate: Gate, error: Option<&str>) -> String {
    let error = error.map(|e| format!(r#"<p class="gate-error" role="alert">{}</p>"#, esc(e))).unwrap_or_default();
    let body = match gate {
        Gate::SignIn => format!(
            r#"<h1>Sign in to Hyve</h1>{error}
<form class="gate-form" method="post" action="/login">
<input type="text" name="username" value="hyve" autocomplete="username" hidden>
<label class="field"><span>Password</span><input class="input" type="password" name="password" autocomplete="current-password" required autofocus></label>
<button class="btn primary" type="submit">Sign in</button></form>
<p class="muted small">Forgot it? Stop Hyve, run <code>hyve --reset-password</code> (with the same <code>--data-dir</code>), start it again and set a new one with the setup code it prints.</p>"#
        ),
        Gate::Setup => format!(
            r#"<h1>Welcome to Hyve</h1><p class="muted">Choose the password for this panel.</p>{error}
<form class="gate-form" method="post" action="/setup">
<label class="field"><span>Setup code</span><input class="input mono" name="code" placeholder="ABCD-EFGH" autocomplete="off" autocapitalize="characters" spellcheck="false" required autofocus></label>
<input type="text" name="username" value="hyve" autocomplete="username" hidden>
<label class="field"><span>New password (at least {min} characters)</span><input class="input" type="password" name="password" minlength="{min}" autocomplete="new-password" required></label>
<label class="field"><span>Repeat the password</span><input class="input" type="password" name="confirm" minlength="{min}" autocomplete="new-password" required></label>
<button class="btn primary" type="submit">Set password and sign in</button></form>
<p class="muted small">The setup code proves the server is yours: Hyve prints it when it starts (in a terminal, the
start-up banner; on AutoNode, the website's Logs). On the computer running Hyve you can also set the password in Settings → Web.</p>"#,
            min = auth::MIN_PASSWORD
        ),
        Gate::Blocked => r#"<h1>Too many tries</h1><p class="muted">Wait ten minutes, then try again.</p>"#.to_string(),
    };
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Hyve</title><link rel="icon" href="/assets/logo.svg"><link rel="stylesheet" href="/assets/style.css?v={VERSION}"></head>
<body class="locked"><main class="lock-card glass"><img src="/assets/logo.svg" width="64" alt="">
{body}<p class="muted small">v{VERSION} · Made by Akulav</p></main></body></html>"#
    )
}

#[derive(Deserialize)]
struct LoginForm {
    #[serde(default)]
    password: String,
}

#[derive(Deserialize)]
struct SetupForm {
    #[serde(default)]
    code: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    confirm: String,
}

async fn login(State(web): State<Web>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Form(f): Form<LoginForm>) -> Response {
    let st = &web.state;
    let ip = visitor(peer.ip(), &headers);
    if blocked(ip) {
        return too_many();
    }
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "cross-origin request refused").into_response();
    }
    if !auth::has_password(st) {
        return Redirect::to("/").into_response();
    }
    if auth::verify_async(st, f.password).await {
        let id = auth::new_session(st, false);
        crate::logln(&format!("[web] signed in from {ip}"));
        return signed_in("/", &id, false, proxied_https(peer.ip(), &headers));
    }
    record_failure(ip);
    crate::logln(&format!("[web] wrong password from {ip}"));
    (StatusCode::UNAUTHORIZED, Html(gate_page(Gate::SignIn, Some("Wrong password.")))).into_response()
}

async fn setup(State(web): State<Web>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Form(f): Form<SetupForm>) -> Response {
    let st = &web.state;
    let ip = visitor(peer.ip(), &headers);
    if blocked(ip) {
        return too_many();
    }
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "cross-origin request refused").into_response();
    }
    let Some(code) = auth::setup_code(st) else { return Redirect::to("/").into_response() };
    if !auth::code_matches(&code, &f.code) {
        record_failure(ip);
        crate::logln(&format!("[web] wrong setup code from {ip}"));
        return (StatusCode::UNAUTHORIZED, Html(gate_page(Gate::Setup, Some("That setup code isn't right. Copy it from Hyve's log.")))).into_response();
    }
    if let Err(e) = auth::check_new_password(&f.password, &f.confirm) {
        return (StatusCode::BAD_REQUEST, Html(gate_page(Gate::Setup, Some(&format!("{}.", capitalize(&e.to_string())))))).into_response();
    }
    let password = f.password;
    let hash = match tokio::task::spawn_blocking(move || auth::hash_password(&password)).await {
        Ok(Ok(h)) => h,
        _ => return (StatusCode::INTERNAL_SERVER_ERROR, "could not store the password").into_response(),
    };
    if let Err(e) = auth::set_password(st, hash, None) {
        crate::logln(&format!("[web] cannot save the password: {e:#}"));
        return (StatusCode::INTERNAL_SERVER_ERROR, "could not save the password").into_response();
    }
    crate::logln(&format!("[web] password set from {ip}"));
    st.notify();
    let id = auth::new_session(st, false);
    signed_in("/", &id, false, proxied_https(peer.ip(), &headers))
}

async fn logout(State(web): State<Web>, headers: HeaderMap) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "cross-origin request refused").into_response();
    }
    if let Some(c) = cookie_value(&headers) {
        auth::end_session(&web.state, &c);
    }
    let mut resp = Redirect::to("/").into_response();
    let cookie = format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0");
    resp.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&cookie).unwrap());
    resp
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

async fn index() -> impl IntoResponse {
    let glue = dioxus_liveview::interpreter_glue("/ws");
    Html(format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Hyve</title><link rel="icon" href="/assets/logo.svg"><link rel="stylesheet" href="/assets/style.css?v={VERSION}"></head>
<body><div id="main"><div class="boot"><img src="/assets/logo.svg" width="72" alt=""><p>Connecting…</p></div></div>
<div id="conn-lost">Connection lost - reconnecting…</div>
<script src="/assets/app.js?v={VERSION}"></script>
{glue}
</body></html>"#
    ))
}

async fn ws(State(web): State<Web>, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(session) = cookie_value(&headers) else { return StatusCode::UNAUTHORIZED.into_response() };
    let local = auth::session_is_local(&web.state, &session);
    let state = web.state.clone();
    let pool = web.pool.clone();
    upgrade.on_upgrade(move |socket| async move {
        let ctx_session = crate::ui::SessionCtx { cookie: session.clone(), local };
        let st = state.clone();
        let page = pool.launch_virtualdom(dioxus_liveview::axum_socket(socket), move || {
            dioxus::prelude::VirtualDom::new(crate::ui::App).with_root_context(crate::ui::Ctx(st)).with_root_context(ctx_session)
        });
        // signing out (here or "everywhere") or a password change closes the page's connection
        let ended = async {
            loop {
                tokio::time::sleep(Duration::from_secs(3)).await;
                if !auth::session_valid(&state, &session) {
                    break;
                }
            }
        };
        tokio::select! {
            _ = page => {}
            _ = ended => {}
        }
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
                // streamed to disk piece by piece: a big mod never sits in memory whole
                let tmp = state.paths.tmp.join(format!("mod-{}.part", uuid::Uuid::new_v4().simple()));
                match stream_to_file(field, &tmp).await {
                    Ok(()) => {
                        let (st, i, n, t) = (state.clone(), id.clone(), name.clone(), tmp.clone());
                        match tokio::task::spawn_blocking(move || crate::instance::add_mod_file(&st, &i, &n, &t)).await {
                            Ok(Ok(n)) => saved.push(n),
                            Ok(Err(e)) => errors.push(format!("{e:#}")),
                            Err(e) => errors.push(e.to_string()),
                        }
                    }
                    Err(e) => {
                        let _ = tokio::fs::remove_file(&tmp).await;
                        errors.push(format!("{name}: {e}"));
                    }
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

async fn stream_to_file(mut field: axum::extract::multipart::Field<'_>, to: &std::path::Path) -> anyhow::Result<()> {
    use tokio::io::AsyncWriteExt;
    if let Some(dir) = to.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let mut f = tokio::fs::File::create(to).await?;
    while let Some(chunk) = field.chunk().await? {
        f.write_all(&chunk).await?;
    }
    f.flush().await?;
    Ok(())
}

/// Backup imports arrive in pieces (app.js sends 16 MiB), so a proxy's upload limit (Cloudflare: 100 MB)
/// doesn't stop a big world.
const IMPORT_CHUNK_MAX: usize = 20 * 1024 * 1024;
const IMPORT_MAX: u64 = 64 * 1024 * 1024 * 1024;

#[derive(Deserialize)]
struct ChunkQuery {
    upload: String,
    #[serde(default)]
    offset: u64,
    #[serde(default)]
    finish: Option<String>,
    #[serde(default)]
    name: String,
}

fn json_err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, axum::Json(serde_json::json!({ "error": msg.into() }))).into_response()
}

/// One piece of a backup upload: appended at `offset` to `data/tmp/upload-<upload>.part`; with `finish`,
/// the file is handed to the import task.
async fn import_chunk(State(web): State<Web>, Path(id): Path<String>, Query(q): Query<ChunkQuery>, body: axum::body::Bytes) -> Response {
    let st = web.state.clone();
    if st.instance(&id).is_none() {
        return json_err(StatusCode::NOT_FOUND, "instance not found");
    }
    if !(8..=64).contains(&q.upload.len()) || !q.upload.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return json_err(StatusCode::BAD_REQUEST, "bad upload id");
    }
    let part = st.paths.tmp.join(format!("upload-{}.part", q.upload));
    // one piece at a time: a piece sent again (the browser lost the answer) must not be appended twice
    static PIECES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = PIECES.lock().await;
    let have = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
    if !body.is_empty() {
        if have != q.offset {
            return (StatusCode::CONFLICT, axum::Json(serde_json::json!({ "error": "upload out of order", "have": have }))).into_response();
        }
        if have + body.len() as u64 > IMPORT_MAX {
            let _ = tokio::fs::remove_file(&part).await;
            return json_err(StatusCode::PAYLOAD_TOO_LARGE, "that file is too big (64 GB at most)");
        }
        if have == 0 {
            forget_stale_uploads(&st.paths.tmp).await;
        }
        let write = async {
            use tokio::io::AsyncWriteExt;
            let mut f = tokio::fs::OpenOptions::new().create(true).append(true).open(&part).await?;
            f.write_all(&body).await?;
            f.flush().await
        };
        if let Err(e) = write.await {
            let _ = tokio::fs::remove_file(&part).await;
            return json_err(StatusCode::INTERNAL_SERVER_ERROR, format!("cannot save the upload: {e}"));
        }
    }
    let have = have + body.len() as u64;
    if q.finish.is_none() {
        return axum::Json(serde_json::json!({ "have": have })).into_response();
    }
    if !q.name.to_ascii_lowercase().ends_with(".zip") {
        let _ = tokio::fs::remove_file(&part).await;
        return json_err(StatusCode::BAD_REQUEST, "choose a .zip file");
    }
    if have == 0 {
        return json_err(StatusCode::BAD_REQUEST, "the file is empty");
    }
    let file = st.paths.tmp.join(format!("upload-{}.zip", q.upload));
    if let Err(e) = tokio::fs::rename(&part, &file).await {
        return json_err(StatusCode::INTERNAL_SERVER_ERROR, format!("cannot save the upload: {e}"));
    }
    match crate::actions::import_backup(&st, &id, file, q.name) {
        Ok(_) => axum::Json(serde_json::json!({ "ok": "Uploaded - importing it now (progress at the top of the page)." })).into_response(),
        Err(e) => json_err(StatusCode::CONFLICT, format!("{e:#}")),
    }
}

/// Pieces of uploads that were never finished (closed tab, lost connection), after a day.
async fn forget_stale_uploads(tmp: &std::path::Path) {
    let Ok(mut rd) = tokio::fs::read_dir(tmp).await else { return };
    while let Ok(Some(e)) = rd.next_entry().await {
        let name = e.file_name().to_string_lossy().to_string();
        let old = e.metadata().await.ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(86_400));
        if name.starts_with("upload-") && name.ends_with(".part") && old {
            let _ = tokio::fs::remove_file(e.path()).await;
        }
    }
}

async fn status(State(web): State<Web>) -> impl IntoResponse {
    let st = &web.state;
    // one lock at a time (never runtimes while holding instances)
    let list = st.instances.read().clone();
    let rt = st.runtimes.read();
    let instances: Vec<serde_json::Value> = list
        .iter()
        .map(|i| {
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
    drop(rt);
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
        assert_eq!(client_ip(&req_from("127.0.0.1:5000", &[("host", "127.0.0.1:7520")])), ip("127.0.0.1"));
        assert_eq!(client_ip(&req_from("[::1]:5000", &[("host", "[::1]:7520")])), ip("::1"));
        assert_eq!(client_ip(&req_from("127.0.0.1:5000", &[("host", "localhost")])), ip("127.0.0.1"));
        // DNS rebinding: a foreign name pointed at 127.0.0.1 is not the desktop window (no lockout exemption)
        assert_eq!(client_ip(&req_from("127.0.0.1:5000", &[("host", "evil.example:7520")])), ip("0.0.0.0"));
        // a direct visitor can't choose its address
        assert_eq!(client_ip(&req_from("192.0.2.4:5000", &[("x-real-ip", "127.0.0.1")])), ip("192.0.2.4"));
        let https = |peer: &str, proto: &'static str| {
            let r = req_from(peer, &[("x-forwarded-proto", proto)]);
            proxied_https(peer_of(&r).unwrap(), r.headers())
        };
        assert!(https("127.0.0.1:5000", "https"));
        assert!(!https("192.0.2.4:5000", "https"));
        assert!(!https("127.0.0.1:5000", "http"));
    }

    #[test]
    fn reads_cookie_and_checks_origin() {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("a=1; hyve_session=abc; b=2"));
        assert_eq!(cookie_value(&h).as_deref(), Some("abc"));
        h.insert(header::HOST, HeaderValue::from_static("127.0.0.1:7520"));
        assert!(same_origin(&h));
        h.insert(header::ORIGIN, HeaderValue::from_static("http://127.0.0.1:7520"));
        assert!(same_origin(&h));
        h.insert(header::ORIGIN, HeaderValue::from_static("http://evil.example"));
        assert!(!same_origin(&h));
        // a script on another site can't reach the API, but a link from another site still opens the panel
        h.insert(header::ORIGIN, HeaderValue::from_static("http://127.0.0.1:7520"));
        h.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        h.insert("sec-fetch-mode", HeaderValue::from_static("cors"));
        assert!(!same_origin(&h));
        h.insert("sec-fetch-mode", HeaderValue::from_static("navigate"));
        assert!(same_origin(&h));
        assert!(auth::same("abc", "abc") && !auth::same("abc", "abd") && !auth::same("abc", "ab"));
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
