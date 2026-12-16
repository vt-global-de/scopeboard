//! HTTP tests of the complete router against a real database and a local
//! Git repository. Skipped without `SCOPEBOARD_TEST_DATABASE_URL`.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use leptos::prelude::LeptosOptions;
use scopeboard_core::model::Role;
use scopeboard_store::Scopeboard;
use scopeboard_store::config::{Config, GitMode};
use serde_json::{Value, json};
use tower::ServiceExt;

const ORIGIN: &str = "http://board.test";
const HOST: &str = "board.test";
const ADMIN_PASSWORD: &str = "ein sicheres Passwort";

async fn setup(dir: &std::path::Path) -> Option<(Arc<Scopeboard>, Router)> {
    let (service, router) = setup_empty(dir).await?;
    service.create_user(None, "admin", "", "", ADMIN_PASSWORD, Role::Admin, "test").await.expect("admin");
    Some((service, router))
}

/// A fresh instance without any account.
async fn setup_empty(dir: &std::path::Path) -> Option<(Arc<Scopeboard>, Router)> {
    let Some(url) = scopeboard_store::db::testing::test_database_url() else {
        eprintln!("SCOPEBOARD_TEST_DATABASE_URL nicht gesetzt, Test übersprungen");
        return None;
    };
    let schema = scopeboard_store::db::testing::fresh_schema(&url).await;
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        public_url: Some(ORIGIN.into()),
        data_dir: dir.to_path_buf(),
        database_url: url,
        database_schema: Some(schema),
        cookie_secure: false,
        session_ttl: Duration::from_secs(3600),
        trust_proxy_headers: false,
        git_mode: GitMode::Local,
        branch: "main".into(),
        fetch_interval: Duration::from_secs(60),
        committer_name: "Scopeboard Test".into(),
        committer_email: "scopeboard@test".into(),
        webhook_secret: Some("ein-webhook-geheimnis-123".into()),
    };
    let service = Scopeboard::start(config, None).await.expect("start");
    let options = LeptosOptions::builder().output_name("scopeboard").site_root(dir.to_string_lossy().to_string()).build();
    let router = crate::web::router(service.clone(), options);
    Some((service, router))
}

async fn send(router: &Router, req: Request<Body>) -> Response {
    router.clone().oneshot(req).await.expect("response")
}

async fn body_text(response: Response) -> String {
    let bytes = axum::body::to_bytes(response.into_body(), 10 * 1024 * 1024).await.expect("body");
    String::from_utf8_lossy(&bytes).into_owned()
}

async fn body_json(response: Response) -> Value {
    serde_json::from_str(&body_text(response).await).expect("json")
}

fn location(response: &Response) -> String {
    response.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string()
}

fn form_login(user: &str, password: &str, origin: Option<&str>) -> Request<Body> {
    let mut req =
        Request::post("/anmelden").header(header::HOST, HOST).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(origin) = origin {
        req = req.header(header::ORIGIN, origin);
    }
    let body = format!("username={user}&password={}&weiter=%2Fp%2Fweb", password.replace(' ', "+"));
    req.body(Body::from(body)).unwrap()
}

fn api(method: &str, path: &str, token: &str, body: Option<Value>) -> Request<Body> {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-scopeboard-source", "vscode");
    match body {
        Some(body) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(body.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    }
}

#[tokio::test]
async fn browser_login_and_pages() {
    let dir = tempfile::tempdir().unwrap();
    let Some((_service, router)) = setup(dir.path()).await else { return };

    let res = send(&router, Request::get("/healthz").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = send(&router, Request::get("/readyz").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::OK);

    // Pages need a session.
    let res = send(&router, Request::get("/p/web?x=1").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), "/anmelden?weiter=/p/web%3Fx%3D1");
    let res = send(&router, Request::get("/api/v1/projects").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    let res = send(&router, Request::get("/anmelden").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let html = body_text(res).await;
    assert!(html.contains("Username"), "{html}");
    assert!(html.contains("nonce="), "hydration scripts carry the CSP nonce");

    // Cross-site and origin-less form posts are refused.
    let res = send(&router, form_login("admin", ADMIN_PASSWORD, None)).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let res = send(&router, form_login("admin", ADMIN_PASSWORD, Some("https://evil.test"))).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let res = send(&router, form_login("admin", "falsch", Some(ORIGIN))).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert!(location(&res).starts_with("/anmelden?fehler="), "{}", location(&res));

    let res = send(&router, form_login("admin", ADMIN_PASSWORD, Some(ORIGIN))).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), "/p/web");
    let cookie = res.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().to_string();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"), "{cookie}");
    let session = cookie.split(';').next().unwrap().to_string();

    let page = |path: &str| Request::get(path).header(header::COOKIE, &session).body(Body::empty()).unwrap();
    let res = send(&router, page("/")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers().get(header::CONTENT_SECURITY_POLICY).is_some());
    let html = body_text(res).await;
    assert!(html.contains("Projects"), "{html}");
    assert!(html.contains("No projects yet"), "{html}");

    // Logged-in users skip the login form.
    let res = send(&router, page("/anmelden")).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);

    // Unknown pages render the not-found page.
    let res = send(&router, page("/gibt-es-nicht")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    let logout = Request::post("/abmelden")
        .header(header::COOKIE, &session)
        .header(header::ORIGIN, ORIGIN)
        .header(header::HOST, HOST)
        .body(Body::empty())
        .unwrap();
    let res = send(&router, logout).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let res = send(&router, page("/")).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER, "session ended");
}

#[tokio::test]
async fn rest_api_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let Some((service, router)) = setup(dir.path()).await else { return };
    let admin = service.db().user_by_name("admin".into()).await.unwrap().unwrap().info;
    let token = service.create_api_token(&admin, "test", "test").await.unwrap();

    let res = send(&router, api("GET", "/api/v1/me", &token, None)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["username"], "admin");
    let res = send(&router, api("GET", "/api/v1/me", "sbt_falsch", None)).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    let project = json!({
        "name": "Web-Relaunch", "slug": "web", "key": "WEB", "description": "Neue Website",
        "repos": [{ "remote": "git@gitlab.example:team/web.git" }]
    });
    let res = send(&router, api("POST", "/api/v1/projects", &token, Some(project))).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["result"], "saved");

    let res = send(&router, api("GET", "/api/v1/projects?remote=https://gitlab.example/team/web", &token, None)).await;
    let list = body_json(res).await;
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");

    let card = json!({ "title": "Startseite bauen", "status": "todo", "body": "## Nächster Schritt\n\nEntwurf\n\n## Aufgaben\n\n- [ ] Layout\n" });
    let res = send(&router, api("POST", "/api/v1/projects/web/cards", &token, Some(card))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let saved = body_json(res).await;
    assert_eq!(saved["card_id"], "WEB-001", "{saved}");
    let base = saved["version"].as_str().unwrap().to_string();

    // Two clients edit from the same version: different fields merge…
    let res = send(
        &router,
        api(
            "PATCH",
            "/api/v1/projects/web/cards/WEB-001",
            &token,
            Some(json!({ "base_version": base, "status": "in_progress" })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = send(
        &router,
        api(
            "PATCH",
            "/api/v1/projects/web/cards/WEB-001",
            &token,
            Some(json!({ "base_version": base, "title": "Startseite fertig bauen" })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["merged"], true);

    // …the same field conflicts and is kept as draft.
    let res = send(
        &router,
        api("PATCH", "/api/v1/projects/web/cards/WEB-001", &token, Some(json!({ "base_version": base, "status": "review" }))),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let conflict = body_json(res).await;
    assert_eq!(conflict["result"], "conflict");
    let res = send(&router, api("GET", "/api/v1/drafts?project=web", &token, None)).await;
    assert_eq!(body_json(res).await.as_array().unwrap().len(), 1);

    let res = send(&router, api("GET", "/api/v1/projects/web/cards/WEB-001", &token, None)).await;
    let detail = body_json(res).await;
    assert_eq!(detail["title"], "Startseite fertig bauen");
    assert_eq!(detail["status"], "in_progress");

    let res = send(&router, api("GET", "/api/v1/projects/web/context?format=markdown", &token, None)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/markdown"));
    assert!(body_text(res).await.contains("Startseite fertig bauen"));

    let res = send(&router, api("GET", "/api/v1/projects/web/history", &token, None)).await;
    let history = body_json(res).await;
    assert!(history.as_array().unwrap().iter().any(|c| c["source"] == "vscode"), "{history}");

    let res = send(&router, api("DELETE", "/api/v1/projects/web/cards/WEB-001", &token, None)).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "base_version required");

    // Viewers read but do not write.
    service.create_user(Some(&admin), "leser", "Leser", "", "noch ein Passwort", Role::Viewer, "test").await.unwrap();
    let viewer = service.db().user_by_name("leser".into()).await.unwrap().unwrap().info;
    let viewer_token = service.create_api_token(&viewer, "lesen", "test").await.unwrap();
    let res = send(&router, api("GET", "/api/v1/projects/web", &viewer_token, None)).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res =
        send(&router, api("POST", "/api/v1/projects/web/cards", &viewer_token, Some(json!({ "title": "x", "status": "todo" }))))
            .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // The board page renders the cards on the server.
    let session = {
        let res = send(&router, form_login("admin", ADMIN_PASSWORD, Some(ORIGIN))).await;
        res.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string()
    };
    let res = send(&router, Request::get("/p/web").header(header::COOKIE, &session).body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let html = body_text(res).await;
    assert!(html.contains("Startseite fertig bauen"), "{html}");
    assert!(html.contains("WEB-001"));

    // Webhook: wrong secret refused, right one accepted.
    let hook = |secret: &str| Request::post("/api/webhooks/git").header("x-gitlab-token", secret).body(Body::empty()).unwrap();
    assert_eq!(send(&router, hook("falsch")).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(send(&router, hook("ein-webhook-geheimnis-123")).await.status(), StatusCode::ACCEPTED);
}

fn form_setup(code: &str, user: &str, password: &str, repeat: &str) -> Request<Body> {
    let body = format!(
        "code={}&username={user}&display_name=Erste+Admin&password={}&password_repeat={}",
        code.replace(' ', "+"),
        password.replace(' ', "+"),
        repeat.replace(' ', "+")
    );
    Request::post("/einrichten")
        .header(header::HOST, HOST)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body))
        .unwrap()
}

#[tokio::test]
async fn first_run_setup() {
    let dir = tempfile::tempdir().unwrap();
    let Some((service, router)) = setup_empty(dir.path()).await else { return };
    let code = service.setup_code().to_string();

    // Without an account every page and the login lead to the setup.
    for path in ["/", "/p/web", "/anmelden"] {
        let res = send(&router, Request::get(path).body(Body::empty()).unwrap()).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER, "{path}");
        assert_eq!(location(&res), "/einrichten", "{path}");
    }
    let res = send(&router, Request::get("/api/v1/projects").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let res = send(&router, Request::get("/einrichten").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let html = body_text(res).await;
    assert!(html.contains("Setup code"), "{html}");

    // Wrong code, mismatching passwords and foreign origins are refused.
    let res = send(&router, form_setup("AAAA-AAAA-AAAA", "chefin", "ein sicheres Passwort", "ein sicheres Passwort")).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert!(location(&res).starts_with("/einrichten?fehler="), "{}", location(&res));
    let res = send(&router, form_setup(&code, "chefin", "ein sicheres Passwort", "ein anderes Passwort")).await;
    assert!(location(&res).starts_with("/einrichten?fehler="), "{}", location(&res));
    let mut foreign = form_setup(&code, "chefin", "ein sicheres Passwort", "ein sicheres Passwort");
    foreign.headers_mut().insert(header::ORIGIN, "https://evil.test".parse().unwrap());
    assert_eq!(send(&router, foreign).await.status(), StatusCode::FORBIDDEN);
    assert!(service.needs_setup().await);

    // The right code (typed loosely) creates the admin and signs in.
    let typed = code.to_lowercase().replace('-', " ");
    let res = send(&router, form_setup(&typed, "chefin", "ein sicheres Passwort", "ein sicheres Passwort")).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), "/");
    let cookie = res.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().to_string();
    assert!(cookie.contains("HttpOnly"), "{cookie}");
    let session = cookie.split(';').next().unwrap().to_string();
    let user = service.db().user_by_name("chefin".into()).await.unwrap().unwrap().info;
    assert_eq!(user.role, Role::Admin);
    assert_eq!(user.display_name, "Erste Admin");

    // Afterwards the setup is closed and the session works.
    assert!(!service.needs_setup().await);
    let res = send(&router, Request::get("/einrichten").body(Body::empty()).unwrap()).await;
    assert_eq!(location(&res), "/anmelden");
    let res = send(&router, form_setup(&code, "zweite", "ein sicheres Passwort", "ein sicheres Passwort")).await;
    assert!(location(&res).starts_with("/einrichten?fehler=") || location(&res) == "/anmelden", "{}", location(&res));
    assert!(service.db().user_by_name("zweite".into()).await.unwrap().is_none());
    let res = send(&router, Request::get("/").header(header::COOKIE, &session).body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = send(&router, Request::get("/anmelden").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn interface_language() {
    let dir = tempfile::tempdir().unwrap();
    let Some((service, router)) = setup(dir.path()).await else { return };

    // API errors follow Accept-Language; the default is English.
    let res = send(&router, Request::get("/api/v1/projects").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(res).await["error"], "Not signed in.");
    let req = Request::get("/api/v1/projects").header(header::ACCEPT_LANGUAGE, "de-DE,de;q=0.9").body(Body::empty()).unwrap();
    let res = send(&router, req).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(res).await["error"], "Nicht angemeldet.");

    // Without a language hint the interface is English.
    let html = body_text(send(&router, Request::get("/anmelden").body(Body::empty()).unwrap()).await).await;
    assert!(html.contains("Username") && html.contains(r#"lang="en""#), "{html}");

    let admin = service.db().user_by_name("admin".into()).await.unwrap().unwrap().info;
    let token = service.create_api_token(&admin, "test", "test").await.unwrap();
    let mut req = api("GET", "/api/v1/projects/gibt-es-nicht", &token, None);
    req.headers_mut().insert(header::ACCEPT_LANGUAGE, "en".parse().unwrap());
    let res = send(&router, req).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_json(res).await["error"], "The project `gibt-es-nicht` does not exist.");

    // The login page follows the browser language, the cookie overrides it.
    let res = send(&router, Request::get("/anmelden").header(header::ACCEPT_LANGUAGE, "en").body(Body::empty()).unwrap()).await;
    let html = body_text(res).await;
    assert!(html.contains("Username") && html.contains(r#"lang="en""#), "{html}");
    let req = Request::get("/anmelden")
        .header(header::ACCEPT_LANGUAGE, "en")
        .header(header::COOKIE, "scopeboard_lang=de")
        .body(Body::empty())
        .unwrap();
    let html = body_text(send(&router, req).await).await;
    assert!(html.contains("Benutzername") && html.contains(r#"lang="de""#), "{html}");

    // The choice is stored per account and applies without a cookie.
    service.set_language(&admin, Some("en")).await.unwrap();
    let res = send(&router, form_login("admin", ADMIN_PASSWORD, Some(ORIGIN))).await;
    let session = res.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
    let res = send(&router, Request::get("/").header(header::COOKIE, &session).body(Body::empty()).unwrap()).await;
    let html = body_text(res).await;
    assert!(html.contains("No projects yet."), "{html}");
    assert!(service.set_language(&admin, Some("fr")).await.is_err());
}

#[tokio::test]
async fn access_log_sessions_and_administration() {
    use scopeboard_core::model::{AccessEvent, AccessLogQuery};

    let dir = tempfile::tempdir().unwrap();
    let Some((service, router)) = setup(dir.path()).await else { return };
    let admin = service.db().user_by_name("admin".into()).await.unwrap().unwrap().info;

    // A failed and a successful sign-in; the session remembers the browser.
    let res = send(&router, form_login("admin", "falsches Passwort", Some(ORIGIN))).await;
    assert!(location(&res).starts_with("/anmelden?fehler="));
    let mut req = form_login("admin", ADMIN_PASSWORD, Some(ORIGIN));
    req.headers_mut().insert(header::USER_AGENT, "Mozilla/5.0 (X11; Linux x86_64) Firefox/133.0".parse().unwrap());
    let res = send(&router, req).await;
    let session = res.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
    let token = session.trim_start_matches("scopeboard_session=");
    let sessions = service.own_sessions(&admin, Some(token)).await.unwrap();
    assert_eq!(sessions.len(), 1);
    assert!(sessions[0].current && sessions[0].user_agent.contains("Firefox"));

    // The administration pages render for admins.
    for (path, text) in [
        ("/admin/protokoll", "Access log"),
        ("/admin/system", "Planning repo"),
        ("/admin/konten", "Sessions"),
        ("/konto", "End all others"),
    ] {
        let req = Request::get(path).header(header::COOKIE, &session).body(Body::empty()).unwrap();
        let res = send(&router, req).await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        let html = body_text(res).await;
        assert!(html.contains(text), "{path}: {text} fehlt");
    }

    // The current session cannot be ended from the list, only by signing out.
    let err = service.end_own_sessions(&admin, Some(sessions[0].id), Some(token), "test").await.unwrap_err();
    assert!(err.to_string().contains("Abmelden"), "{err}");

    // Administration of another account is logged with the acting admin.
    let id = service.create_user(Some(&admin), "bert", "Bert", "", "noch ein Passwort", Role::Viewer, "10.0.0.5").await.unwrap();
    service.update_user(&admin, id, "Bert", "", Role::Editor, false, "10.0.0.5").await.unwrap();
    service.update_user(&admin, id, "Bert", "", Role::Editor, true, "10.0.0.5").await.unwrap();
    let page = service.access_log(&admin, &AccessLogQuery { username: Some("bert".into()), ..Default::default() }).await.unwrap();
    let events: Vec<_> = page.entries.iter().map(|e| e.event).collect();
    assert_eq!(events, vec![AccessEvent::AccountLocked, AccessEvent::RoleChanged, AccessEvent::AccountCreated]);
    assert_eq!(page.entries[1].detail, "viewer → editor");
    assert_eq!(page.entries[1].actor.as_deref(), Some("admin"));
    assert_eq!(page.entries[1].client, "10.0.0.5");

    // Signing out is logged and ends the session.
    let req =
        Request::post("/abmelden").header(header::ORIGIN, ORIGIN).header(header::COOKIE, &session).body(Body::empty()).unwrap();
    send(&router, req).await;
    assert!(service.own_sessions(&admin, None).await.unwrap().is_empty());

    // CSV export: admins only, filtered like the page.
    let admin_token = service.create_api_token(&admin, "export", "test").await.unwrap();
    let res = send(&router, api("GET", "/api/v1/admin/access-log.csv?username=admin", &admin_token, None)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/csv"));
    let csv = body_text(res).await;
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0], "time,event,result,account,actor,client,detail");
    for expected in [",token_created,success,admin,", ",logout,success,admin,", ",login,success,admin,"] {
        assert!(lines.iter().any(|l| l.contains(expected)), "{expected} fehlt in:\n{csv}");
    }
    // The account filter also finds what the account did to others.
    assert!(lines.iter().any(|l| l.contains(",role_changed,success,bert,admin,10.0.0.5,viewer → editor")), "{csv}");
    let res =
        send(&router, api("GET", "/api/v1/admin/access-log.csv?username=admin&event=login_failed", &admin_token, None)).await;
    let csv = body_text(res).await;
    let lines: Vec<&str> = csv.lines().skip(1).collect();
    assert_eq!(lines.len(), 1, "{csv}");
    assert!(lines[0].contains(",login_failed,failure,admin,") && lines[0].ends_with(",wrong_password"), "{csv}");
    let res = send(&router, api("GET", "/api/v1/admin/access-log.csv?from=gestern", &admin_token, None)).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);

    service.update_user(&admin, id, "Bert", "", Role::Viewer, false, "test").await.unwrap();
    let bert = service.db().user_by_id(id).await.unwrap().unwrap().info;
    let viewer_token = service.create_api_token(&bert, "lesen", "test").await.unwrap();
    let res = send(&router, api("GET", "/api/v1/admin/access-log.csv", &viewer_token, None)).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert!(service.access_log(&bert, &AccessLogQuery::default()).await.is_err());
    assert!(service.system_info(&bert).await.is_err());

    // Retention is bounded; the system overview reports the database and the log.
    assert!(service.set_log_retention_days(&admin, 0).await.is_err());
    service.set_log_retention_days(&admin, 30).await.unwrap();
    let info = service.system_info(&admin).await.unwrap();
    assert!(info.database_ok);
    assert_eq!(info.log_retention_days, 30);
    assert_eq!(info.accounts, 2);
    assert!(info.log_entries >= 8);
    assert!(info.repo_size > 0);
    service.maintenance_once().await;
}
