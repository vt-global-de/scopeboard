//! HTTP layer: routing, authentication, login, change stream and webhook.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, FromRef, FromRequest, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use futures::Stream;
use leptos::prelude::*;
use leptos_axum::{LeptosRoutes, generate_route_list};
use scopeboard_app::api::ssr::RequestAuth;
use scopeboard_app::i18n::{LANG_COOKIE, Lang, translate_message};
use scopeboard_app::{App, shell};
use scopeboard_core::model::{ChangeSource, UserInfo};
use scopeboard_store::auth::{API_TOKEN_PREFIX, SESSION_COOKIE, secrets_equal};
use scopeboard_store::{Scopeboard, ServiceError};
use serde::Deserialize;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use tower_http::compression::CompressionLayer;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

use crate::rest;

#[derive(Clone, FromRef)]
pub struct AppState {
    pub leptos_options: LeptosOptions,
    pub service: Arc<Scopeboard>,
}

/// How the current request authenticated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthKind {
    None,
    Session,
    Token,
}

/// Account of a request as seen by the REST API.
#[derive(Debug, Clone)]
pub struct Caller {
    pub user: Option<UserInfo>,
    pub kind: AuthKind,
}

impl Caller {
    /// Channel recorded in commits. API clients may name themselves.
    pub fn source(&self, headers: &HeaderMap) -> ChangeSource {
        let named = headers.get("x-scopeboard-source").and_then(|v| v.to_str().ok()).and_then(ChangeSource::parse);
        match (self.kind, named) {
            (AuthKind::Token, Some(source)) if source != ChangeSource::System => source,
            (AuthKind::Token, _) => ChangeSource::Api,
            _ => ChangeSource::Web,
        }
    }
}

fn leptos_options(listen: SocketAddr) -> LeptosOptions {
    let env = |name: &str, default: &str| std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.into());
    LeptosOptions::builder()
        .output_name(env("LEPTOS_OUTPUT_NAME", "scopeboard"))
        .site_root(env("LEPTOS_SITE_ROOT", "target/site"))
        .site_pkg_dir(env("LEPTOS_SITE_PKG_DIR", "pkg"))
        .site_addr(listen)
        .env(if env("LEPTOS_ENV", "PROD").eq_ignore_ascii_case("DEV") {
            leptos::config::Env::DEV
        } else {
            leptos::config::Env::PROD
        })
        .reload_port(env("LEPTOS_RELOAD_PORT", "3001").parse::<u32>().unwrap_or(3001))
        .build()
}

pub fn router(service: Arc<Scopeboard>, leptos_options: LeptosOptions) -> Router {
    let state = AppState { leptos_options: leptos_options.clone(), service: service.clone() };
    let routes = generate_route_list(App);

    let context = {
        let service = service.clone();
        move || {
            provide_context(service.clone());
            content_security_policy();
        }
    };

    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/anmelden", post(login))
        .route("/einrichten", post(setup))
        .route("/abmelden", post(logout))
        .route("/api/events", get(events))
        .route("/api/webhooks/git", post(webhook))
        .nest("/api/v1", rest::routes())
        .leptos_routes_with_context(&state, routes, context.clone(), {
            let options = leptos_options.clone();
            move || shell(options.clone())
        })
        .fallback(leptos_axum::file_and_error_handler_with_context::<AppState, _>(context, shell))
        .layer(middleware::from_fn_with_state(state.clone(), authenticate))
        .layer(middleware::from_fn(localize_errors))
        .layer(CompressionLayer::new())
        .layer(SetResponseHeaderLayer::if_not_present(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")))
        .layer(SetResponseHeaderLayer::if_not_present(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")))
        .layer(SetResponseHeaderLayer::if_not_present(header::REFERRER_POLICY, HeaderValue::from_static("same-origin")))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Content security policy with a fresh nonce for the hydration scripts.
fn content_security_policy() {
    leptos::nonce::provide_nonce();
    let (Some(nonce), Some(response)) = (leptos::nonce::use_nonce(), use_context::<leptos_axum::ResponseOptions>()) else {
        return;
    };
    let policy = format!(
        "default-src 'self'; script-src 'self' 'nonce-{nonce}' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: https:; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; \
         frame-ancestors 'none'"
    );
    if let Ok(value) = HeaderValue::from_str(&policy) {
        response.insert_header(header::CONTENT_SECURITY_POLICY, value);
    }
}

pub async fn serve(service: Arc<Scopeboard>) -> Result<(), String> {
    let listen = service.config().listen;
    let app = router(service, leptos_options(listen));
    let listener = tokio::net::TcpListener::bind(listen).await.map_err(|e| format!("{listen}: {e}"))?;
    tracing::info!(%listen, "Scopeboard hört");
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| e.to_string())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("Beende");
}

// ---- authentication ---------------------------------------------------------

fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

/// Client address for login throttling; behind a trusted proxy the address
/// the proxy appended last.
fn client_address(req: &Request, trust_proxy: bool) -> String {
    if trust_proxy {
        let forwarded = req
            .headers()
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(str::trim)
            .rfind(|v| !v.is_empty());
        if let Some(addr) = forwarded {
            return addr.to_string();
        }
    }
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip().to_string())
        .unwrap_or_else(|| "unbekannt".into())
}

/// `scheme://host[:port]` without path.
fn origin_host(value: &str) -> Option<&str> {
    let rest = value.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    (!host.is_empty()).then_some(host)
}

/// Whether a state-changing browser request comes from this site.
fn same_origin(headers: &HeaderMap, public_url: Option<&str>) -> bool {
    match headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        Some("same-origin") => return true,
        Some("cross-site" | "same-site") => return false,
        _ => {}
    }
    let source = headers
        .get(header::ORIGIN)
        .or_else(|| headers.get(header::REFERER))
        .and_then(|v| v.to_str().ok())
        .filter(|v| *v != "null");
    let Some(source) = source.and_then(origin_host) else {
        return false;
    };
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    let public = public_url.and_then(origin_host);
    host.is_some_and(|h| h.eq_ignore_ascii_case(source)) || public.is_some_and(|p| p.eq_ignore_ascii_case(source))
}

fn is_public(path: &str) -> bool {
    matches!(path, "/anmelden" | "/einrichten" | "/healthz" | "/readyz" | "/favicon.svg" | "/api/webhooks/git")
        || path.starts_with("/pkg/")
}

fn is_unsafe(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

pub fn json_error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}

/// Language of an API client: the language cookie of the web interface,
/// otherwise `Accept-Language`, otherwise English.
fn request_lang(headers: &HeaderMap) -> Lang {
    cookie_value(headers, LANG_COOKIE)
        .and_then(Lang::parse)
        .or_else(|| headers.get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()).and_then(Lang::from_accept_language))
        .unwrap_or(Lang::En)
}

/// Translates the `error` field of JSON error responses into the client's
/// language. Messages are written in German; other responses pass through.
async fn localize_errors(req: Request, next: Next) -> Response {
    let lang = request_lang(req.headers());
    let response = next.run(req).await;
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if lang == Lang::De || !is_json || !(response.status().is_client_error() || response.status().is_server_error()) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024).await else {
        return parts.status.into_response();
    };
    let mut value: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return Response::from_parts(parts, axum::body::Body::from(bytes)),
    };
    if let Some(message) = value.get("error").and_then(|m| m.as_str()) {
        value["error"] = serde_json::Value::String(translate_message(lang, message));
    }
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, axum::body::Body::from(value.to_string()))
}

/// Percent-encodes a query parameter value.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

async fn authenticate(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let service = &state.service;
    let config = service.config();
    let headers = req.headers().clone();
    let path = req.uri().path().to_string();

    let mut auth = RequestAuth { client: client_address(&req, config.trust_proxy_headers), ..Default::default() };
    let mut kind = AuthKind::None;
    if let Some(token) = bearer_token(&headers) {
        if !token.starts_with(API_TOKEN_PREFIX) {
            return json_error(StatusCode::UNAUTHORIZED, "Ungültiger API-Token.");
        }
        match service.api_token_user(token).await {
            Ok(Some(user)) => {
                auth.user = Some(user);
                kind = AuthKind::Token;
            }
            Ok(None) => return json_error(StatusCode::UNAUTHORIZED, "Ungültiger API-Token."),
            Err(err) => return json_error(StatusCode::SERVICE_UNAVAILABLE, err.to_string()),
        }
    } else if let Some(token) = cookie_value(&headers, SESSION_COOKIE).filter(|t| !t.is_empty()) {
        match service.session_user(token).await {
            Ok(Some(user)) => {
                auth.user = Some(user);
                auth.session_token = Some(token.to_string());
                kind = AuthKind::Session;
            }
            Ok(None) => {}
            Err(err) => tracing::warn!(error = %err, "Sitzung konnte nicht geprüft werden"),
        }
    }

    // Browsers send cookies along with cross-site requests; API tokens are
    // not sent automatically and need no origin check. The webhook carries
    // its own secret.
    if is_unsafe(req.method())
        && kind != AuthKind::Token
        && path != "/api/webhooks/git"
        && !same_origin(&headers, config.public_url.as_deref())
    {
        tracing::warn!(%path, "Anfrage fremder Herkunft abgewiesen");
        return json_error(StatusCode::FORBIDDEN, "Anfrage fremder Herkunft abgewiesen.");
    }

    // First run: no account exists yet, every page leads to the setup.
    if auth.user.is_none() && !path.starts_with("/api/") && !path.starts_with("/pkg/") {
        let setup_open = service.needs_setup().await;
        let page = !matches!(path.as_str(), "/einrichten" | "/healthz" | "/readyz" | "/favicon.svg");
        if setup_open && page {
            return Redirect::to("/einrichten").into_response();
        }
        if !setup_open && path == "/einrichten" && req.method() == Method::GET {
            return Redirect::to("/anmelden").into_response();
        }
    }

    if auth.user.is_none() && !is_public(&path) {
        if path.starts_with("/api/") {
            return json_error(StatusCode::UNAUTHORIZED, "Nicht angemeldet.");
        }
        let target = req.uri().path_and_query().map_or("/", |p| p.as_str());
        return Redirect::to(&format!("/anmelden?weiter={}", encode(target))).into_response();
    }
    if auth.user.is_some() && path == "/anmelden" && req.method() == Method::GET {
        return Redirect::to("/").into_response();
    }

    req.extensions_mut().insert(Caller { user: auth.user.clone(), kind });
    req.extensions_mut().insert(auth);
    next.run(req).await
}

// ---- login --------------------------------------------------------------------

#[derive(Deserialize)]
struct LoginForm {
    username: String,
    password: String,
    #[serde(default)]
    weiter: String,
}

fn safe_next(next: &str) -> &str {
    if next.starts_with('/')
        && !next.starts_with("//")
        && !next.contains('\\')
        && !next.starts_with("/anmelden")
        && !next.starts_with("/einrichten")
    {
        next
    } else {
        "/"
    }
}

fn session_cookie(service: &Scopeboard, value: &str, max_age: u64) -> HeaderValue {
    let secure = if service.config().cookie_secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{SESSION_COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"))
        .expect("cookie is ASCII")
}

fn user_agent(req: &Request) -> String {
    req.headers().get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string()
}

async fn login(State(state): State<AppState>, req: Request) -> Response {
    let client = req.extensions().get::<RequestAuth>().map(|a| a.client.clone()).unwrap_or_default();
    let agent = user_agent(&req);
    let Form(form) = match Form::<LoginForm>::from_request(req, &()).await {
        Ok(form) => form,
        Err(_) => return Redirect::to("/anmelden").into_response(),
    };
    let next = safe_next(&form.weiter).to_string();
    match state.service.login(&form.username, &form.password, &client, &agent).await {
        Ok((token, _)) => {
            let cookie = session_cookie(&state.service, &token, state.service.config().session_ttl.as_secs());
            ([(header::SET_COOKIE, cookie)], Redirect::to(&next)).into_response()
        }
        Err(err) => {
            let message = match err {
                ServiceError::Storage(_) => "Die Anmeldung ist gerade nicht möglich.".to_string(),
                other => other.to_string(),
            };
            Redirect::to(&format!("/anmelden?fehler={}&weiter={}", encode(&message), encode(&next))).into_response()
        }
    }
}

#[derive(Deserialize)]
struct SetupForm {
    code: String,
    username: String,
    #[serde(default)]
    display_name: String,
    password: String,
    password_repeat: String,
}

/// First-run setup: creates the first admin account and signs it in.
async fn setup(State(state): State<AppState>, req: Request) -> Response {
    let client = req.extensions().get::<RequestAuth>().map(|a| a.client.clone()).unwrap_or_default();
    let agent = user_agent(&req);
    let Form(form) = match Form::<SetupForm>::from_request(req, &()).await {
        Ok(form) => form,
        Err(_) => return Redirect::to("/einrichten").into_response(),
    };
    let fail = |message: &str| Redirect::to(&format!("/einrichten?fehler={}", encode(message))).into_response();
    if form.password != form.password_repeat {
        return fail("Die Passwörter stimmen nicht überein.");
    }
    match state.service.setup_admin(&form.code, &form.username, &form.display_name, &form.password, &client, &agent).await {
        Ok((token, _)) => {
            let cookie = session_cookie(&state.service, &token, state.service.config().session_ttl.as_secs());
            ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
        }
        Err(ServiceError::Storage(_)) => fail("Die Einrichtung ist gerade nicht möglich."),
        Err(err) => fail(&err.to_string()),
    }
}

async fn logout(State(state): State<AppState>, req: Request) -> Response {
    let auth = req.extensions().get::<RequestAuth>().cloned().unwrap_or_default();
    if let Some(token) = auth.session_token
        && let Err(err) = state.service.logout(&token, &auth.client).await
    {
        tracing::warn!(error = %err, "Sitzung konnte nicht beendet werden");
    }
    ([(header::SET_COOKIE, session_cookie(&state.service, "", 0))], Redirect::to("/anmelden")).into_response()
}

// ---- health, events, webhook --------------------------------------------------

async fn healthz() -> &'static str {
    "ok"
}

async fn readyz(State(state): State<AppState>) -> Response {
    if !state.service.is_ready() {
        let reason = state.service.not_ready_reason().unwrap_or_else(|| "startet".into());
        return (StatusCode::SERVICE_UNAVAILABLE, reason).into_response();
    }
    if !state.service.database_ok().await {
        return (StatusCode::SERVICE_UNAVAILABLE, "Datenbank nicht erreichbar").into_response();
    }
    "ok".into_response()
}

async fn events(State(state): State<AppState>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let stream = BroadcastStream::new(state.service.subscribe()).filter_map(|item| {
        // Lagging receivers get one generic event, so the page reloads.
        let event = match item {
            Ok(change) => Event::default().event("change").json_data(change).ok()?,
            Err(_) => Event::default().event("change").data("{}"),
        };
        Some(Ok(event))
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(25)))
}

/// Push notification of the Git server (GitLab: `X-Gitlab-Token`).
async fn webhook(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(secret) = state.service.config().webhook_secret.as_deref() else {
        return json_error(StatusCode::NOT_FOUND, "Webhook ist nicht eingerichtet.");
    };
    let sent = headers
        .get("x-gitlab-token")
        .or_else(|| headers.get(HeaderName::from_static("x-scopeboard-token")))
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !secrets_equal(sent, secret) {
        tracing::warn!("Webhook mit falschem Geheimnis abgewiesen");
        return json_error(StatusCode::UNAUTHORIZED, "Ungültiges Webhook-Geheimnis.");
    }
    state.service.request_sync();
    StatusCode::ACCEPTED.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(HeaderName::from_static(name), HeaderValue::from_str(value).unwrap());
        }
        map
    }

    #[test]
    fn origin_checks() {
        assert!(same_origin(&headers(&[("sec-fetch-site", "same-origin")]), None));
        assert!(!same_origin(&headers(&[("sec-fetch-site", "cross-site"), ("origin", "https://a")]), None));
        assert!(same_origin(&headers(&[("origin", "https://board.example"), ("host", "board.example")]), None));
        assert!(!same_origin(&headers(&[("origin", "https://evil.example"), ("host", "board.example")]), None));
        assert!(same_origin(&headers(&[("origin", "https://board.example")]), Some("https://board.example/")));
        assert!(!same_origin(&headers(&[("host", "board.example")]), None));
        assert!(same_origin(&headers(&[("referer", "https://board.example/p/x"), ("host", "board.example")]), None));
        assert!(!same_origin(&headers(&[("origin", "null"), ("host", "board.example")]), None));
    }

    #[test]
    fn cookies_and_tokens() {
        let h = headers(&[("cookie", "a=1; scopeboard_session=abc; b=2")]);
        assert_eq!(cookie_value(&h, SESSION_COOKIE), Some("abc"));
        let h = headers(&[("authorization", "Bearer sbt_x")]);
        assert_eq!(bearer_token(&h), Some("sbt_x"));
    }

    #[test]
    fn redirect_targets() {
        assert_eq!(safe_next("/p/x?y=1"), "/p/x?y=1");
        assert_eq!(safe_next("//evil.example"), "/");
        assert_eq!(safe_next("https://evil.example"), "/");
        assert_eq!(safe_next("/\\evil"), "/");
        assert_eq!(encode("/p/a b?c=ä"), "/p/a%20b%3Fc%3D%C3%A4");
    }
}
