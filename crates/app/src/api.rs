//! Server functions: the only bridge between the interface and the service.
//!
//! Every function checks the account of the request itself; the server
//! middleware only resolves who is calling (session cookie or API token).

use leptos::prelude::*;
use leptos::server_fn::codec::Json;
use scopeboard_core::model::{
    AccessLogPage, AccessLogQuery, AccountSummary, ApiTokenSummary, BoardSettings, BoardView, CardDetail, CardInput,
    CardRevision, CommitInfo, ConflictResolution, DocumentView, DraftSummary, ImportPreview, ProjectContext, ProjectSummary,
    Role, SessionInfo, StorageStatus, SystemInfo, UserInfo, WriteOutcome,
};

/// Text of a server function error without the framework prefix.
pub fn error_text(err: &ServerFnError) -> String {
    match err {
        ServerFnError::ServerError(msg) => msg.clone(),
        ServerFnError::Request(_) => crate::i18n::t("Der Server ist nicht erreichbar.").into(),
        other => other.to_string(),
    }
}

#[cfg(feature = "ssr")]
pub mod ssr {
    //! Helpers available while the server handles a request.

    use std::sync::Arc;

    use leptos::prelude::*;
    use scopeboard_core::model::{ChangeSource, UserInfo};
    use scopeboard_store::{Actor, Scopeboard, ServiceError};

    /// Who sends the current request. Inserted by the server middleware.
    #[derive(Debug, Clone, Default)]
    pub struct RequestAuth {
        pub user: Option<UserInfo>,
        /// Token of the browser session, if the request carries one.
        pub session_token: Option<String>,
        /// Client address used to throttle failed logins.
        pub client: String,
    }

    pub fn service() -> Result<Arc<Scopeboard>, ServerFnError> {
        use_context::<Arc<Scopeboard>>().ok_or_else(|| ServerFnError::new(crate::i18n::t("Der Dienst ist nicht verfügbar.")))
    }

    pub fn request_auth() -> RequestAuth {
        use_context::<http::request::Parts>().and_then(|parts| parts.extensions.get::<RequestAuth>().cloned()).unwrap_or_default()
    }

    pub fn current_user() -> Result<UserInfo, ServerFnError> {
        request_auth().user.ok_or_else(|| fail(ServiceError::Unauthorized))
    }

    pub fn editor() -> Result<Actor, ServerFnError> {
        let user = current_user()?;
        if !user.role.can_edit() {
            return Err(fail(ServiceError::Forbidden));
        }
        Ok(Actor { user, source: ChangeSource::Web })
    }

    /// Converts a service error and sets a fitting status code.
    pub fn fail(err: ServiceError) -> ServerFnError {
        use http::StatusCode;
        let status = match &err {
            ServiceError::Unauthorized => StatusCode::UNAUTHORIZED,
            ServiceError::Forbidden => StatusCode::FORBIDDEN,
            ServiceError::NotFound(_) => StatusCode::NOT_FOUND,
            ServiceError::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            ServiceError::Throttled(_) => StatusCode::TOO_MANY_REQUESTS,
            ServiceError::NotReady(_) => StatusCode::SERVICE_UNAVAILABLE,
            ServiceError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        if let Some(response) = use_context::<leptos_axum::ResponseOptions>() {
            response.set_status(status);
        }
        // Messages of the service are German; translate them for the caller.
        ServerFnError::new(crate::i18n::translate_message(crate::i18n::resolve(), &err.to_string()))
    }
}

#[cfg(feature = "ssr")]
use ssr::*;

// ---- account ----------------------------------------------------------------

#[server]
pub async fn whoami() -> Result<Option<UserInfo>, ServerFnError> {
    Ok(request_auth().user)
}

#[server(input = Json)]
pub async fn change_password(current: String, new_password: String) -> Result<(), ServerFnError> {
    let user = current_user()?;
    let auth = request_auth();
    service()?
        .change_own_password(&user, &current, &new_password, auth.session_token.as_deref(), &auth.client)
        .await
        .map_err(fail)
}

/// Stores the interface language of the signed-in account; anonymous callers
/// keep it in the cookie only.
#[server(input = Json)]
pub async fn set_language(language: Option<String>) -> Result<(), ServerFnError> {
    let Some(user) = request_auth().user else { return Ok(()) };
    service()?.set_language(&user, language.as_deref()).await.map_err(fail)
}

#[server]
pub async fn list_api_tokens() -> Result<Vec<ApiTokenSummary>, ServerFnError> {
    let user = current_user()?;
    service()?.list_api_tokens(&user).await.map_err(fail)
}

#[server(input = Json)]
pub async fn create_api_token(name: String) -> Result<String, ServerFnError> {
    let user = current_user()?;
    service()?.create_api_token(&user, &name, &request_auth().client).await.map_err(fail)
}

#[server(input = Json)]
pub async fn delete_api_token(id: i64) -> Result<(), ServerFnError> {
    let user = current_user()?;
    service()?.delete_api_token(&user, id, &request_auth().client).await.map_err(fail)
}

#[server]
pub async fn list_own_sessions() -> Result<Vec<SessionInfo>, ServerFnError> {
    let user = current_user()?;
    service()?.own_sessions(&user, request_auth().session_token.as_deref()).await.map_err(fail)
}

/// Ends one own session, or all others with `id = None`.
#[server(input = Json)]
pub async fn end_own_sessions(id: Option<i64>) -> Result<(), ServerFnError> {
    let user = current_user()?;
    let auth = request_auth();
    service()?.end_own_sessions(&user, id, auth.session_token.as_deref(), &auth.client).await.map_err(fail)
}

// ---- administration ---------------------------------------------------------

#[server]
pub async fn list_users() -> Result<Vec<AccountSummary>, ServerFnError> {
    let user = current_user()?;
    service()?.list_users(&user).await.map_err(fail)
}

#[server(input = Json)]
pub async fn create_user(
    username: String,
    display_name: String,
    email: String,
    password: String,
    role: Role,
) -> Result<i64, ServerFnError> {
    let user = current_user()?;
    service()?
        .create_user(Some(&user), &username, &display_name, &email, &password, role, &request_auth().client)
        .await
        .map_err(fail)
}

#[server(input = Json)]
pub async fn update_user(id: i64, display_name: String, email: String, role: Role, disabled: bool) -> Result<(), ServerFnError> {
    let user = current_user()?;
    service()?.update_user(&user, id, &display_name, &email, role, disabled, &request_auth().client).await.map_err(fail)
}

#[server(input = Json)]
pub async fn reset_user_password(id: i64, password: String) -> Result<(), ServerFnError> {
    let user = current_user()?;
    service()?.reset_password(Some(&user), id, &password, &request_auth().client).await.map_err(fail)
}

#[server(input = Json)]
pub async fn delete_user(id: i64) -> Result<(), ServerFnError> {
    let user = current_user()?;
    service()?.delete_user(&user, id, &request_auth().client).await.map_err(fail)
}

#[server(input = Json)]
pub async fn list_user_sessions(id: i64) -> Result<Vec<SessionInfo>, ServerFnError> {
    let user = current_user()?;
    service()?.user_sessions(&user, id).await.map_err(fail)
}

/// Ends one session of an account, or all of them with `session = None`.
#[server(input = Json)]
pub async fn end_user_sessions(id: i64, session: Option<i64>) -> Result<(), ServerFnError> {
    let user = current_user()?;
    service()?.end_user_sessions(&user, id, session, &request_auth().client).await.map_err(fail)
}

#[server(input = Json)]
pub async fn get_access_log(query: AccessLogQuery) -> Result<AccessLogPage, ServerFnError> {
    let user = current_user()?;
    service()?.access_log(&user, &query).await.map_err(fail)
}

#[server]
pub async fn get_log_retention() -> Result<u32, ServerFnError> {
    let user = current_user()?;
    if !user.role.is_admin() {
        return Err(fail(scopeboard_store::ServiceError::Forbidden));
    }
    service()?.log_retention_days().await.map_err(fail)
}

#[server(input = Json)]
pub async fn set_log_retention(days: u32) -> Result<(), ServerFnError> {
    let user = current_user()?;
    service()?.set_log_retention_days(&user, days).await.map_err(fail)
}

#[server]
pub async fn get_system_info() -> Result<SystemInfo, ServerFnError> {
    let user = current_user()?;
    service()?.system_info(&user).await.map_err(fail)
}

// ---- reading ----------------------------------------------------------------

#[server]
pub async fn get_storage_status() -> Result<StorageStatus, ServerFnError> {
    current_user()?;
    Ok(service()?.storage_status().await)
}

#[server]
pub async fn list_projects() -> Result<Vec<ProjectSummary>, ServerFnError> {
    current_user()?;
    service()?.projects().map_err(fail)
}

#[server(input = Json)]
pub async fn get_board(slug: String) -> Result<BoardView, ServerFnError> {
    current_user()?;
    service()?.board(&slug).map_err(fail)
}

#[server(input = Json)]
pub async fn get_card(slug: String, id: String) -> Result<CardDetail, ServerFnError> {
    current_user()?;
    service()?.card(&slug, &id).map_err(fail)
}

#[server(input = Json)]
pub async fn get_card_version(slug: String, id: String, version: String) -> Result<CardDetail, ServerFnError> {
    current_user()?;
    service()?.card_version(&slug, &id, &version).await.map_err(fail)
}

#[server(input = Json)]
pub async fn get_card_history(slug: String, id: String) -> Result<Vec<CardRevision>, ServerFnError> {
    current_user()?;
    service()?.card_history(&slug, &id).await.map_err(fail)
}

#[server(input = Json)]
pub async fn get_scope(slug: String) -> Result<DocumentView, ServerFnError> {
    current_user()?;
    service()?.scope(&slug).map_err(fail)
}

#[server(input = Json)]
pub async fn get_settings(slug: String) -> Result<(BoardSettings, String), ServerFnError> {
    current_user()?;
    service()?.board_settings(&slug).map_err(fail)
}

#[server(input = Json)]
pub async fn get_history(slug: String) -> Result<Vec<CommitInfo>, ServerFnError> {
    current_user()?;
    service()?.history(&slug, 200).await.map_err(fail)
}

#[server(input = Json)]
pub async fn get_context(slug: String) -> Result<ProjectContext, ServerFnError> {
    current_user()?;
    service()?.context(&slug).map_err(fail)
}

// ---- writing ----------------------------------------------------------------

#[server(input = Json)]
pub async fn create_project(name: String, slug: String, key: String, description: String) -> Result<WriteOutcome, ServerFnError> {
    use scopeboard_core::model::NewProject;
    use scopeboard_store::ops::Operation;
    let actor = editor()?;
    let project = NewProject { name, slug, key, description, repos: Vec::new(), scope: String::new() };
    service()?.write(&actor, Operation::CreateProject { project }).await.map_err(fail)
}

#[server(input = Json)]
pub async fn create_card(slug: String, title: String, status: String) -> Result<WriteOutcome, ServerFnError> {
    use scopeboard_store::ops::Operation;
    let actor = editor()?;
    let input = CardInput { title, status, labels: Vec::new(), body: String::new(), order: None };
    service()?.write(&actor, Operation::CreateCard { project: slug, input }).await.map_err(fail)
}

#[server(input = Json)]
pub async fn move_card(
    slug: String,
    id: String,
    base_version: String,
    status: String,
    order: Option<f64>,
) -> Result<WriteOutcome, ServerFnError> {
    use scopeboard_core::model::CardPatch;
    let actor = editor()?;
    let patch = CardPatch { status: Some(status), order, ..Default::default() };
    let op = scopeboard_store::change::patch_card(&slug, &id, &base_version, patch);
    service()?.write(&actor, op).await.map_err(fail)
}

#[server(input = Json)]
pub async fn save_card(slug: String, id: String, base_version: String, input: CardInput) -> Result<WriteOutcome, ServerFnError> {
    let actor = editor()?;
    let op = scopeboard_store::change::update_card(&slug, &id, &base_version, input);
    service()?.write(&actor, op).await.map_err(fail)
}

/// Ticks or unticks the `index`-th task of a card, based on the version the
/// browser shows. Concurrent changes are merged like any other edit.
#[server(input = Json)]
pub async fn toggle_task(slug: String, id: String, base_version: String, index: usize) -> Result<WriteOutcome, ServerFnError> {
    use scopeboard_core::model::CardPatch;
    let actor = editor()?;
    let service = service()?;
    let base = service.card_version(&slug, &id, &base_version).await.map_err(fail)?;
    let body = scopeboard_core::markdown::toggle_task(&base.body, index)
        .ok_or_else(|| ServerFnError::new("Diesen Punkt gibt es in der Karte nicht mehr."))?;
    let patch = CardPatch { body: Some(body), ..Default::default() };
    let op = scopeboard_store::change::patch_card(&slug, &id, &base_version, patch);
    service.write(&actor, op).await.map_err(fail)
}

#[server(input = Json)]
pub async fn delete_card(slug: String, id: String, base_version: String) -> Result<WriteOutcome, ServerFnError> {
    use scopeboard_store::ops::Operation;
    let actor = editor()?;
    service()?.write(&actor, Operation::DeleteCard { project: slug, card: id, base_version }).await.map_err(fail)
}

#[server(input = Json)]
pub async fn restore_card(
    slug: String,
    id: String,
    base_version: String,
    from_version: String,
) -> Result<WriteOutcome, ServerFnError> {
    use scopeboard_store::ops::Operation;
    let actor = editor()?;
    service()?.write(&actor, Operation::RestoreCard { project: slug, card: id, base_version, from_version }).await.map_err(fail)
}

#[server(input = Json)]
pub async fn save_scope(slug: String, base_version: String, content: String) -> Result<WriteOutcome, ServerFnError> {
    use scopeboard_store::ops::Operation;
    let actor = editor()?;
    let base_version = Some(base_version).filter(|v| !v.is_empty());
    service()?.write(&actor, Operation::UpdateScope { project: slug, base_version, content }).await.map_err(fail)
}

#[server(input = Json)]
pub async fn save_settings(slug: String, base_version: String, settings: BoardSettings) -> Result<WriteOutcome, ServerFnError> {
    use scopeboard_store::ops::Operation;
    let actor = editor()?;
    service()?.write(&actor, Operation::UpdateBoard { project: slug, base_version, settings }).await.map_err(fail)
}

#[server(input = Json)]
pub async fn preview_import(slug: String, markdown: String) -> Result<ImportPreview, ServerFnError> {
    editor()?;
    let board = service()?.board(&slug).map_err(fail)?;
    let open = board.columns.first().map(|c| c.id.clone()).unwrap_or_else(|| "backlog".into());
    Ok(scopeboard_core::import::preview(&markdown, &open, &board.done_status))
}

#[server(input = Json)]
pub async fn run_import(slug: String, markdown: String, with_scope: bool) -> Result<WriteOutcome, ServerFnError> {
    use scopeboard_core::model::ChangeSource;
    use scopeboard_store::ops::Operation;
    let mut actor = editor()?;
    actor.source = ChangeSource::Import;
    let service = service()?;
    let board = service.board(&slug).map_err(fail)?;
    let open = board.columns.first().map(|c| c.id.clone()).unwrap_or_else(|| "backlog".into());
    let preview = scopeboard_core::import::preview(&markdown, &open, &board.done_status);
    let scope = if with_scope && !preview.scope.trim().is_empty() { Some(preview.scope) } else { None };
    service.write(&actor, Operation::Import { project: slug, scope, cards: preview.cards }).await.map_err(fail)
}

// ---- drafts -------------------------------------------------------------------

#[server(input = Json)]
pub async fn list_drafts(project: Option<String>) -> Result<Vec<DraftSummary>, ServerFnError> {
    current_user()?;
    service()?.drafts(project.as_deref()).await.map_err(fail)
}

#[server(input = Json)]
pub async fn retry_draft(id: i64, resolutions: Vec<ConflictResolution>) -> Result<WriteOutcome, ServerFnError> {
    let actor = editor()?;
    service()?.retry_draft(&actor.user, id, resolutions).await.map_err(fail)
}

#[server(input = Json)]
pub async fn discard_draft(id: i64) -> Result<(), ServerFnError> {
    let actor = editor()?;
    service()?.discard_draft(&actor.user, id).await.map_err(fail)
}
