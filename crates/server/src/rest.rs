//! REST API `/api/v1` for editors, scripts and AI tools.
//!
//! Every write names the version it is based on (`base_version`, the Git
//! blob id returned by the read). The answer tells whether the change was
//! saved, merged, kept as draft or is in conflict.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use scopeboard_core::model::{
    AccessLogEntry, AccessLogQuery, BoardSettings, CardInput, CardPatch, NewProject, UserInfo, WriteOutcome, format_iso,
};
use scopeboard_store::ops::Operation;
use scopeboard_store::{Actor, Scopeboard, ServiceError, change};
use serde::Deserialize;

use crate::web::{AppState, Caller, json_error};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/me", get(me))
        .route("/status", get(status))
        .route("/drafts", get(drafts))
        .route("/projects", get(projects).post(create_project))
        .route("/projects/{slug}", get(board))
        .route("/projects/{slug}/scope", get(scope).put(update_scope))
        .route("/projects/{slug}/settings", get(settings).put(update_settings))
        .route("/projects/{slug}/context", get(context))
        .route("/projects/{slug}/history", get(history))
        .route("/projects/{slug}/import", axum::routing::post(import))
        .route("/projects/{slug}/cards", axum::routing::post(create_card))
        .route("/projects/{slug}/cards/{id}", get(card).put(update_card).patch(patch_card).delete(delete_card))
        .route("/projects/{slug}/cards/{id}/history", get(card_history))
        .route("/admin/access-log.csv", get(access_log_csv))
}

type ApiResult = Result<Response, Response>;

fn service_error(err: ServiceError) -> Response {
    let status = match &err {
        ServiceError::Unauthorized => StatusCode::UNAUTHORIZED,
        ServiceError::Forbidden => StatusCode::FORBIDDEN,
        ServiceError::NotFound(_) => StatusCode::NOT_FOUND,
        ServiceError::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
        ServiceError::Throttled(_) => StatusCode::TOO_MANY_REQUESTS,
        ServiceError::NotReady(_) => StatusCode::SERVICE_UNAVAILABLE,
        ServiceError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    json_error(status, err.to_string())
}

fn ok<T: serde::Serialize>(value: T) -> ApiResult {
    Ok(Json(value).into_response())
}

fn user(caller: &Caller) -> Result<UserInfo, Response> {
    caller.user.clone().ok_or_else(|| service_error(ServiceError::Unauthorized))
}

fn actor(caller: &Caller, headers: &HeaderMap) -> Result<Actor, Response> {
    let user = user(caller)?;
    if !user.role.can_edit() {
        return Err(service_error(ServiceError::Forbidden));
    }
    Ok(Actor { user, source: caller.source(headers) })
}

/// Saved and unchanged: 200; kept as draft: 202; conflict: 409.
fn write_response(outcome: WriteOutcome) -> Response {
    let status = match outcome {
        WriteOutcome::Saved { .. } | WriteOutcome::Unchanged => StatusCode::OK,
        WriteOutcome::Pending { .. } => StatusCode::ACCEPTED,
        WriteOutcome::Conflict { .. } => StatusCode::CONFLICT,
    };
    (status, Json(outcome)).into_response()
}

async fn write(service: &Scopeboard, actor: &Actor, op: Operation) -> ApiResult {
    service.write(actor, op).await.map(write_response).map_err(service_error)
}

fn svc(state: &AppState) -> &Arc<Scopeboard> {
    &state.service
}

// ---- reading --------------------------------------------------------------------

async fn me(Extension(caller): Extension<Caller>) -> ApiResult {
    ok(user(&caller)?)
}

async fn status(State(state): State<AppState>, Extension(caller): Extension<Caller>) -> ApiResult {
    user(&caller)?;
    ok(svc(&state).storage_status().await)
}

#[derive(Deserialize)]
struct DraftQuery {
    project: Option<String>,
}

async fn drafts(State(state): State<AppState>, Extension(caller): Extension<Caller>, Query(q): Query<DraftQuery>) -> ApiResult {
    user(&caller)?;
    ok(svc(&state).drafts(q.project.as_deref()).await.map_err(service_error)?)
}

#[derive(Deserialize)]
struct ProjectQuery {
    /// Git remote of a code repository: only projects linked to it.
    remote: Option<String>,
}

async fn projects(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult {
    user(&caller)?;
    let service = svc(&state);
    let list = match q.remote.as_deref().filter(|r| !r.trim().is_empty()) {
        Some(remote) => service.projects_for_remote(remote),
        None => service.projects(),
    };
    ok(list.map_err(service_error)?)
}

async fn board(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(slug): Path<String>) -> ApiResult {
    user(&caller)?;
    ok(svc(&state).board(&slug).map_err(service_error)?)
}

async fn scope(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(slug): Path<String>) -> ApiResult {
    user(&caller)?;
    ok(svc(&state).scope(&slug).map_err(service_error)?)
}

async fn settings(State(state): State<AppState>, Extension(caller): Extension<Caller>, Path(slug): Path<String>) -> ApiResult {
    user(&caller)?;
    let (settings, version) = svc(&state).board_settings(&slug).map_err(service_error)?;
    ok(serde_json::json!({ "settings": settings, "version": version }))
}

#[derive(Deserialize)]
struct ContextQuery {
    format: Option<String>,
}

/// JSON by default; Markdown with `?format=markdown` or `Accept: text/markdown`.
async fn context(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(slug): Path<String>,
    Query(q): Query<ContextQuery>,
    headers: HeaderMap,
) -> ApiResult {
    user(&caller)?;
    let context = svc(&state).context(&slug).map_err(service_error)?;
    let wants_markdown = q.format.as_deref() == Some("markdown")
        || headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains("text/markdown"));
    if wants_markdown {
        return Ok(([(header::CONTENT_TYPE, "text/markdown; charset=utf-8")], context.markdown).into_response());
    }
    ok(context)
}

#[derive(Deserialize)]
struct HistoryQuery {
    limit: Option<usize>,
}

async fn history(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(slug): Path<String>,
    Query(q): Query<HistoryQuery>,
) -> ApiResult {
    user(&caller)?;
    let limit = q.limit.unwrap_or(100).clamp(1, 1000);
    ok(svc(&state).history(&slug, limit).await.map_err(service_error)?)
}

async fn card(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path((slug, id)): Path<(String, String)>,
) -> ApiResult {
    user(&caller)?;
    ok(svc(&state).card(&slug, &id).map_err(service_error)?)
}

async fn card_history(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path((slug, id)): Path<(String, String)>,
) -> ApiResult {
    user(&caller)?;
    ok(svc(&state).card_history(&slug, &id).await.map_err(service_error)?)
}

// ---- writing --------------------------------------------------------------------

async fn create_project(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    Json(project): Json<NewProject>,
) -> ApiResult {
    let actor = actor(&caller, &headers)?;
    write(svc(&state), &actor, Operation::CreateProject { project }).await
}

#[derive(Deserialize)]
struct ScopeUpdate {
    /// Empty or missing if the project has no scope yet.
    #[serde(default)]
    base_version: Option<String>,
    content: String,
}

async fn update_scope(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    Path(slug): Path<String>,
    Json(body): Json<ScopeUpdate>,
) -> ApiResult {
    let actor = actor(&caller, &headers)?;
    let base_version = body.base_version.filter(|v| !v.is_empty());
    write(svc(&state), &actor, Operation::UpdateScope { project: slug, base_version, content: body.content }).await
}

#[derive(Deserialize)]
struct SettingsUpdate {
    base_version: String,
    settings: BoardSettings,
}

async fn update_settings(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    Path(slug): Path<String>,
    Json(body): Json<SettingsUpdate>,
) -> ApiResult {
    let actor = actor(&caller, &headers)?;
    write(svc(&state), &actor, Operation::UpdateBoard { project: slug, base_version: body.base_version, settings: body.settings })
        .await
}

async fn create_card(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    Path(slug): Path<String>,
    Json(input): Json<CardInput>,
) -> ApiResult {
    let actor = actor(&caller, &headers)?;
    write(svc(&state), &actor, Operation::CreateCard { project: slug, input }).await
}

#[derive(Deserialize)]
struct CardUpdate {
    base_version: String,
    #[serde(flatten)]
    input: CardInput,
}

async fn update_card(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    Path((slug, id)): Path<(String, String)>,
    Json(body): Json<CardUpdate>,
) -> ApiResult {
    let actor = actor(&caller, &headers)?;
    write(svc(&state), &actor, change::update_card(&slug, &id, &body.base_version, body.input)).await
}

#[derive(Deserialize)]
struct CardPatchBody {
    base_version: String,
    #[serde(flatten)]
    patch: CardPatch,
}

async fn patch_card(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    Path((slug, id)): Path<(String, String)>,
    Json(body): Json<CardPatchBody>,
) -> ApiResult {
    let actor = actor(&caller, &headers)?;
    write(svc(&state), &actor, change::patch_card(&slug, &id, &body.base_version, body.patch)).await
}

#[derive(Deserialize)]
struct DeleteQuery {
    base_version: Option<String>,
}

async fn delete_card(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    Path((slug, id)): Path<(String, String)>,
    Query(q): Query<DeleteQuery>,
) -> ApiResult {
    let actor = actor(&caller, &headers)?;
    let Some(base_version) = q.base_version.filter(|v| !v.is_empty()) else {
        return Err(json_error(StatusCode::UNPROCESSABLE_ENTITY, "`base_version` fehlt."));
    };
    write(svc(&state), &actor, Operation::DeleteCard { project: slug, card: id, base_version }).await
}

#[derive(Deserialize)]
struct ImportBody {
    markdown: String,
    #[serde(default)]
    with_scope: bool,
}

async fn import(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    headers: HeaderMap,
    Path(slug): Path<String>,
    Json(body): Json<ImportBody>,
) -> ApiResult {
    let mut actor = actor(&caller, &headers)?;
    if actor.source == scopeboard_core::model::ChangeSource::Api {
        actor.source = scopeboard_core::model::ChangeSource::Import;
    }
    let service = svc(&state);
    let board = service.board(&slug).map_err(service_error)?;
    let open = board.columns.first().map_or_else(|| "backlog".to_string(), |c| c.id.clone());
    let preview = scopeboard_core::import::preview(&body.markdown, &open, &board.done_status);
    let scope = (body.with_scope && !preview.scope.trim().is_empty()).then_some(preview.scope);
    write(service, &actor, Operation::Import { project: slug, scope, cards: preview.cards }).await
}

// ---- administration ---------------------------------------------------------------

/// One CSV field. Quotes where needed and defuses values a spreadsheet would
/// read as a formula.
fn csv_field(value: &str) -> String {
    let value = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{value}") } else { value.to_string() };
    if value.contains([',', '"', '\n', '\r']) { format!("\"{}\"", value.replace('"', "\"\"")) } else { value }
}

fn access_log_csv_text(entries: &[AccessLogEntry]) -> String {
    let mut out = String::from("time,event,result,account,actor,client,detail\n");
    for entry in entries {
        let fields = [
            format_iso(entry.at),
            entry.event.as_str().to_string(),
            if entry.event.is_failure() { "failure" } else { "success" }.to_string(),
            entry.username.clone(),
            entry.actor.clone().unwrap_or_default(),
            entry.client.clone(),
            entry.detail.clone(),
        ];
        out.push_str(&fields.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}

/// Access log as CSV, filtered like the page (`from`, `to`, `username`, `event`).
async fn access_log_csv(
    State(state): State<AppState>,
    Extension(caller): Extension<Caller>,
    Query(query): Query<AccessLogQuery>,
) -> ApiResult {
    let user = user(&caller)?;
    let entries = svc(&state).access_log_export(&user, &query).await.map_err(service_error)?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"scopeboard-access-log.csv\""),
            (header::CACHE_CONTROL, "no-store"),
        ],
        access_log_csv_text(&entries),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use scopeboard_core::model::AccessEvent;

    use super::*;

    #[test]
    fn csv_quoting() {
        assert_eq!(csv_field("anna"), "anna");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("sag \"hallo\""), "\"sag \"\"hallo\"\"\"");
        assert_eq!(csv_field("=HYPERLINK(1)"), "'=HYPERLINK(1)");
        let entry = AccessLogEntry {
            id: 1,
            at: 0,
            event: AccessEvent::LoginFailed,
            username: "mallory".into(),
            actor: None,
            client: "10.0.0.9".into(),
            detail: "wrong_password".into(),
        };
        assert_eq!(
            access_log_csv_text(&[entry]),
            "time,event,result,account,actor,client,detail\n1970-01-01T00:00:00Z,login_failed,failure,mallory,,10.0.0.9,wrong_password\n"
        );
    }
}
