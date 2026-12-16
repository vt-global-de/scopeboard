//! Storage and application service of Scopeboard.
//!
//! [`Scopeboard`] is the single write path for every channel (browser, REST
//! API, later MCP and editor integrations): every change carries the version
//! it started from, is merged with concurrent changes, validated, committed
//! and, in remote mode, pushed. Failed pushes keep the change as draft.

pub mod auth;
pub mod config;
pub mod context;
pub mod db;
pub mod git;
pub mod ops;
pub mod repo;
pub mod snapshot;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use scopeboard_core::model::{
    AccessEvent, AccessLogEntry, AccessLogPage, AccessLogQuery, AccountSummary, ApiTokenSummary, BoardSettings, BoardView,
    CardDetail, CardRevision, ChangeEvent, ChangeSource, CommitInfo, ConflictResolution, DocumentView, DraftStatus, DraftSummary,
    ProjectContext, ProjectSummary, Role, SessionInfo, StorageStatus, SystemInfo, UserInfo, WriteOutcome, date_to_epoch,
};
use scopeboard_core::remote::normalize_remote;
use scopeboard_core::{PROJECTS_DIR, card_path, project_dir};
use tokio::sync::{Mutex, Notify, broadcast};

use crate::config::{Config, GitMode, redact_url};
use crate::db::{Db, DbError};
use crate::git::GitError;
use crate::ops::{Applied, BlobSource, CardChange, OpError, Operation};
use crate::repo::{Author, Repo, is_null_blob};
use crate::snapshot::{Snapshot, card_detail};

pub use crate::config::Config as StoreConfig;

#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum ServiceError {
    #[error("Nicht angemeldet.")]
    Unauthorized,
    #[error("Dafür fehlt die Berechtigung.")]
    Forbidden,
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("Zu viele Anmeldeversuche. Bitte in {0} Sekunden erneut versuchen.")]
    Throttled(u64),
    #[error("Das Planungs-Repo ist noch nicht bereit: {0}")]
    NotReady(String),
    #[error("Speicherfehler: {0}")]
    Storage(String),
}

impl From<DbError> for ServiceError {
    fn from(err: DbError) -> Self {
        tracing::error!(error = %err, "Datenbankfehler");
        ServiceError::Storage(err.to_string())
    }
}

impl From<GitError> for ServiceError {
    fn from(err: GitError) -> Self {
        tracing::error!(error = %err, "Git-Fehler");
        ServiceError::Storage(err.to_string())
    }
}

impl From<OpError> for ServiceError {
    fn from(err: OpError) -> Self {
        match err {
            OpError::UnknownProject(_) | OpError::UnknownCard(_) => ServiceError::NotFound(err.to_string()),
            other => ServiceError::Invalid(other.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, ServiceError>;

/// Who triggers a change and through which channel.
#[derive(Debug, Clone)]
pub struct Actor {
    pub user: UserInfo,
    pub source: ChangeSource,
}

impl Actor {
    fn author(&self) -> Author {
        let email = if self.user.email.trim().is_empty() {
            format!("{}@scopeboard.invalid", self.user.username)
        } else {
            self.user.email.clone()
        };
        let name =
            if self.user.display_name.trim().is_empty() { self.user.username.clone() } else { self.user.display_name.clone() };
        Author { name, email }
    }
}

#[derive(Debug, Default, Clone)]
struct SyncState {
    last_fetch_at: Option<i64>,
    last_error: Option<String>,
    not_ready_reason: Option<String>,
}

struct Blobs(HashMap<String, String>);

impl BlobSource for Blobs {
    fn blob(&self, id: &str) -> Option<String> {
        self.0.get(id).cloned()
    }
}

fn required_blobs(op: &Operation) -> Vec<String> {
    match op {
        Operation::UpdateBoard { base_version, .. }
        | Operation::UpdateCard { base_version, .. }
        | Operation::DeleteCard { base_version, .. } => vec![base_version.clone()],
        Operation::UpdateScope { base_version, .. } => base_version.iter().cloned().collect(),
        Operation::RestoreCard { base_version, from_version, .. } => vec![base_version.clone(), from_version.clone()],
        _ => Vec::new(),
    }
}

fn is_object_id(id: &str) -> bool {
    (id.len() == 40 || id.len() == 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// How many times a write is retried after the branch moved on.
const MAX_ATTEMPTS: usize = 4;

/// Setting: days the access log is kept.
const LOG_RETENTION_KEY: &str = "access_log_retention_days";
pub const DEFAULT_LOG_RETENTION_DAYS: u32 = 90;
pub const MAX_LOG_RETENTION_DAYS: u32 = 3650;
/// Entries per page of the access log in the interface.
const LOG_PAGE_SIZE: i64 = 100;
/// Upper bound for one CSV export.
const LOG_EXPORT_LIMIT: i64 = 100_000;

/// Keeps a stored `User-Agent` short.
fn short_agent(user_agent: &str) -> String {
    user_agent.chars().take(300).collect()
}

/// Bytes used by the files below a directory; links are not followed.
fn dir_size(path: &std::path::Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            // `DirEntry::metadata` does not follow symbolic links.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total += meta.len();
            }
        }
    }
    total
}

pub struct Scopeboard {
    config: Config,
    repo: Repo,
    db: Db,
    snapshot: RwLock<Arc<Snapshot>>,
    write_lock: Mutex<()>,
    events: broadcast::Sender<ChangeEvent>,
    sync: std::sync::Mutex<SyncState>,
    sync_notify: Notify,
    ready: AtomicBool,
    db_ready: AtomicBool,
    /// No account exists yet; the first browser visit leads to the setup.
    needs_setup: AtomicBool,
    /// One-time code that authorises the setup; written to the log.
    setup_code: String,
    pub throttle: auth::LoginThrottle,
}

impl Scopeboard {
    /// Opens database and planning repository. In remote mode an unreachable
    /// remote does not stop the start: the service reports not ready and
    /// keeps trying in [`Scopeboard::run_sync_loop`].
    pub async fn start(config: Config, askpass: Option<PathBuf>) -> std::result::Result<Arc<Self>, String> {
        for dir in [config.data_dir.clone(), config.git_home()] {
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let db = Db::connect(&config.database_url, config.database_schema.as_deref()).map_err(|e| e.to_string())?;
        let repo = Repo::new(&config, askpass);
        let (events, _) = broadcast::channel(64);
        let service = Arc::new(Scopeboard {
            config,
            repo,
            db,
            snapshot: RwLock::new(Arc::new(Snapshot::default())),
            write_lock: Mutex::new(()),
            events,
            sync: std::sync::Mutex::new(SyncState::default()),
            sync_notify: Notify::new(),
            ready: AtomicBool::new(false),
            db_ready: AtomicBool::new(false),
            needs_setup: AtomicBool::new(false),
            setup_code: auth::setup_code(),
            throttle: auth::LoginThrottle::default(),
        });
        if let Err(err) = service.init_database().await {
            tracing::warn!(error = %err, "Datenbank noch nicht verfügbar, neuer Versuch folgt");
        }
        if let Err(err) = service.open_repo().await {
            tracing::warn!(error = %err, "Planungs-Repo noch nicht verfügbar, neuer Versuch folgt");
        }
        Ok(service)
    }

    async fn open_repo(&self) -> std::result::Result<(), GitError> {
        let _guard = self.write_lock.lock().await;
        let result = self.repo.open().await;
        match result {
            Ok(()) => {
                self.reload().await?;
                self.ready.store(true, Ordering::SeqCst);
                let mut sync = self.sync.lock().expect("sync state");
                sync.not_ready_reason = None;
                sync.last_error = None;
                if self.repo.mode().is_remote() {
                    sync.last_fetch_at = Some(db::now());
                }
                tracing::info!(mode = self.repo.mode().name(), branch = self.repo.branch(), "Planungs-Repo bereit");
                Ok(())
            }
            Err(err) => {
                // Keep serving an existing clone while the remote is unusable;
                // writes become drafts until it is back.
                // A refused mode switch needs an operator, so it stays visibly unready.
                if !matches!(err, GitError::Diverged(_))
                    && self.repo.dir().join(".git").is_dir()
                    && self.repo.head().await.is_ok()
                    && self.reload().await.is_ok()
                {
                    self.ready.store(true, Ordering::SeqCst);
                }
                let mut sync = self.sync.lock().expect("sync state");
                sync.not_ready_reason = Some(err.to_string());
                sync.last_error = Some(err.to_string());
                Err(err)
            }
        }
    }

    /// Applies migrations and creates the first admin account.
    async fn init_database(&self) -> Result<()> {
        if let Err(err) = self.db.migrate().await {
            if let Ok(mut sync) = self.sync.lock() {
                sync.not_ready_reason = Some(err.to_string());
            }
            return Err(err.into());
        }
        self.check_setup().await?;
        self.db_ready.store(true, Ordering::SeqCst);
        tracing::info!("Datenbank bereit");
        Ok(())
    }

    /// Without any account, Scopeboard waits for the setup in the browser.
    async fn check_setup(&self) -> Result<()> {
        if self.db.count_users().await? == 0 {
            if !self.needs_setup.swap(true, Ordering::SeqCst) {
                tracing::warn!(
                    setup_code = %self.setup_code,
                    "Noch kein Konto vorhanden. Scopeboard im Browser öffnen und mit diesem Einrichtungscode das erste Admin-Konto anlegen."
                );
            }
        } else {
            self.needs_setup.store(false, Ordering::SeqCst);
        }
        Ok(())
    }

    /// Whether the first-run setup is still open. While it is, the database is
    /// asked again, so an account created via `scopeboard user add` ends it.
    pub async fn needs_setup(&self) -> bool {
        if !self.needs_setup.load(Ordering::SeqCst) {
            return false;
        }
        match self.db.count_users().await {
            Ok(0) => true,
            Ok(_) => {
                self.needs_setup.store(false, Ordering::SeqCst);
                false
            }
            Err(_) => true,
        }
    }

    /// The one-time setup code (also written to the log at start).
    pub fn setup_code(&self) -> &str {
        &self.setup_code
    }

    /// Creates the first admin account and opens a session for it.
    pub async fn setup_admin(
        &self,
        code: &str,
        username: &str,
        display_name: &str,
        password: &str,
        client: &str,
        user_agent: &str,
    ) -> Result<(String, UserInfo)> {
        if !self.needs_setup().await {
            return Err(ServiceError::Invalid("Scopeboard ist bereits eingerichtet.".into()));
        }
        // Per client only: the code has ~60 bits, a global lock would only let
        // others block the setup.
        let keys = vec![format!("setup:{client}")];
        if let Some(wait) = self.throttle.blocked_for(&keys) {
            return Err(ServiceError::Throttled(wait.as_secs().max(1)));
        }
        if !auth::secrets_equal(&auth::normalize_setup_code(code), &auth::normalize_setup_code(&self.setup_code)) {
            self.throttle.failure(&keys);
            tracing::warn!(client, "Einrichtung mit falschem Code versucht");
            self.audit(AccessEvent::SetupFailed, username.trim(), None, client, "").await;
            return Err(ServiceError::Invalid("Der Einrichtungscode ist falsch. Er steht im Log des Containers.".into()));
        }
        let username = username.trim();
        auth::check_username(username).map_err(ServiceError::Invalid)?;
        auth::check_password_policy(password, username).map_err(ServiceError::Invalid)?;
        let display_name = display_name.trim();
        let display_name = if display_name.is_empty() { username } else { display_name };
        let hash = auth::hash_password(password).map_err(ServiceError::Storage)?;
        let Some(id) = self.db.create_first_admin(username.to_string(), display_name.to_string(), hash).await? else {
            self.needs_setup.store(false, Ordering::SeqCst);
            return Err(ServiceError::Invalid("Scopeboard ist bereits eingerichtet.".into()));
        };
        self.needs_setup.store(false, Ordering::SeqCst);
        self.throttle.success(&keys);
        let user = self.db.user_by_id(id).await?.ok_or_else(|| ServiceError::Storage("Konto nicht gefunden.".into()))?.info;
        let token = self.open_session(&user, client, user_agent).await?;
        tracing::info!(username = %user.username, client, "Ersteinrichtung abgeschlossen, Admin-Konto angelegt");
        self.audit(AccessEvent::Setup, &user.username, None, client, "").await;
        Ok((token, user))
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Planning repository and database are usable.
    pub fn is_ready(&self) -> bool {
        self.repo_ready() && self.db_ready.load(Ordering::SeqCst)
    }

    fn repo_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    /// Reason why the service is not ready, if any.
    pub fn not_ready_reason(&self) -> Option<String> {
        if self.is_ready() {
            return None;
        }
        Some(self.sync.lock().ok().and_then(|s| s.not_ready_reason.clone()).unwrap_or_else(|| "Start läuft".into()))
    }

    /// Checks that the database still answers.
    pub async fn database_ok(&self) -> bool {
        self.db.ping().await.is_ok()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ChangeEvent> {
        self.events.subscribe()
    }

    /// Requests an immediate synchronisation, for example from a webhook.
    pub fn request_sync(&self) {
        self.sync_notify.notify_one();
    }

    fn current(&self) -> Result<Arc<Snapshot>> {
        if !self.repo_ready() {
            let reason = self.sync.lock().ok().and_then(|s| s.not_ready_reason.clone()).unwrap_or_default();
            return Err(ServiceError::NotReady(reason));
        }
        Ok(self.snapshot.read().expect("snapshot lock").clone())
    }

    /// Re-reads the working copy. Callers hold the write lock.
    async fn reload(&self) -> std::result::Result<Arc<Snapshot>, GitError> {
        let head = self.repo.head().await?;
        if self.snapshot.read().expect("snapshot lock").head == head && !head.is_empty() && self.repo_ready() {
            return Ok(self.snapshot.read().expect("snapshot lock").clone());
        }
        let dir = self.repo.dir().to_path_buf();
        let head_clone = head.clone();
        let mut snapshot = tokio::task::spawn_blocking(move || Snapshot::load(&dir, &head_clone))
            .await
            .map_err(|e| GitError::Spawn(e.to_string()))?;
        // Last change per project from one log call.
        let log = self.repo.log(PROJECTS_DIR, 400).await.unwrap_or_default();
        for (commit, files) in log {
            for (path, _) in files {
                let Some(slug) = path.strip_prefix(&format!("{PROJECTS_DIR}/")).and_then(|p| p.split('/').next()) else {
                    continue;
                };
                if let Some(project) = snapshot.projects.get_mut(slug)
                    && project.last_change.is_none()
                {
                    project.last_change = Some(commit.clone());
                }
            }
        }
        let snapshot = Arc::new(snapshot);
        *self.snapshot.write().expect("snapshot lock") = snapshot.clone();
        Ok(snapshot)
    }

    fn publish(&self, projects: Vec<String>) {
        let head = self.snapshot.read().expect("snapshot lock").head.clone();
        let _ = self.events.send(ChangeEvent { head, projects });
    }

    // ---- reading -------------------------------------------------------------

    pub fn projects(&self) -> Result<Vec<ProjectSummary>> {
        let snapshot = self.current()?;
        let mut list: Vec<_> = snapshot.projects.values().map(|p| p.summary()).collect();
        list.sort_by(|a, b| {
            let ta = a.last_change.as_ref().map_or(0, |c| c.time);
            let tb = b.last_change.as_ref().map_or(0, |c| c.time);
            tb.cmp(&ta).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(list)
    }

    pub fn board(&self, slug: &str) -> Result<BoardView> {
        let snapshot = self.current()?;
        let project =
            snapshot.project(slug).ok_or_else(|| ServiceError::NotFound(format!("Das Projekt `{slug}` existiert nicht.")))?;
        Ok(project.board_view(&snapshot.head))
    }

    pub fn card(&self, slug: &str, id: &str) -> Result<CardDetail> {
        let snapshot = self.current()?;
        let project =
            snapshot.project(slug).ok_or_else(|| ServiceError::NotFound(format!("Das Projekt `{slug}` existiert nicht.")))?;
        project
            .card_detail(id, &snapshot.head)
            .ok_or_else(|| ServiceError::NotFound(format!("Die Karte `{id}` existiert nicht.")))
    }

    /// A card as it was in an earlier version (blob id).
    pub async fn card_version(&self, slug: &str, id: &str, version: &str) -> Result<CardDetail> {
        let snapshot = self.current()?;
        if !is_object_id(version) {
            return Err(ServiceError::Invalid("Ungültige Version.".into()));
        }
        let text =
            self.repo.show(version).await?.ok_or_else(|| ServiceError::NotFound("Diese Fassung existiert nicht.".into()))?;
        let card = scopeboard_core::card::Card::parse(&text).map_err(|e| ServiceError::Invalid(e.to_string()))?;
        if card.id() != id {
            return Err(ServiceError::NotFound("Diese Fassung gehört zu einer anderen Karte.".into()));
        }
        Ok(card_detail(slug, &card, version, &snapshot.head))
    }

    pub fn scope(&self, slug: &str) -> Result<DocumentView> {
        let snapshot = self.current()?;
        let project =
            snapshot.project(slug).ok_or_else(|| ServiceError::NotFound(format!("Das Projekt `{slug}` existiert nicht.")))?;
        Ok(project.scope_view(&snapshot.head))
    }

    pub fn board_settings(&self, slug: &str) -> Result<(BoardSettings, String)> {
        let snapshot = self.current()?;
        let project =
            snapshot.project(slug).ok_or_else(|| ServiceError::NotFound(format!("Das Projekt `{slug}` existiert nicht.")))?;
        let board = project.board.as_ref().ok_or_else(|| ServiceError::Invalid("board.yml ist ungültig.".into()))?;
        Ok((board.settings(), project.board_version.clone()))
    }

    pub async fn history(&self, slug: &str, limit: usize) -> Result<Vec<CommitInfo>> {
        let snapshot = self.current()?;
        if snapshot.project(slug).is_none() {
            return Err(ServiceError::NotFound(format!("Das Projekt `{slug}` existiert nicht.")));
        }
        let prefix = format!("{}/", project_dir(slug));
        Ok(self
            .repo
            .log(&project_dir(slug), limit)
            .await?
            .into_iter()
            .map(|(mut commit, _)| {
                commit.files.retain(|f| f.starts_with(&prefix));
                for file in &mut commit.files {
                    *file = file[prefix.len()..].to_string();
                }
                commit
            })
            .collect())
    }

    pub async fn card_history(&self, slug: &str, id: &str) -> Result<Vec<CardRevision>> {
        self.current()?;
        if !scopeboard_core::ids::is_valid_card_id(id) || !scopeboard_core::ids::is_valid_slug(slug) {
            return Err(ServiceError::NotFound("Unbekannte Karte.".into()));
        }
        let path = card_path(slug, id);
        Ok(self
            .repo
            .log(&path, 200)
            .await?
            .into_iter()
            .map(|(commit, files)| {
                let version = files.iter().find(|(p, _)| *p == path).map(|(_, v)| v.clone()).filter(|v| !is_null_blob(v));
                CardRevision { commit, version }
            })
            .collect())
    }

    pub fn context(&self, slug: &str) -> Result<ProjectContext> {
        let snapshot = self.current()?;
        let project =
            snapshot.project(slug).ok_or_else(|| ServiceError::NotFound(format!("Das Projekt `{slug}` existiert nicht.")))?;
        Ok(context::project_context(project, &snapshot.head))
    }

    /// Projects linked to a code repository remote.
    pub fn projects_for_remote(&self, remote: &str) -> Result<Vec<ProjectSummary>> {
        let wanted =
            normalize_remote(remote).ok_or_else(|| ServiceError::Invalid("Das Git-Remote wird nicht erkannt.".into()))?;
        Ok(self
            .projects()?
            .into_iter()
            .filter(|p| p.repos.iter().any(|r| r.normalized.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&wanted))))
            .collect())
    }

    pub async fn storage_status(&self) -> StorageStatus {
        let head = self.snapshot.read().expect("snapshot lock").head.clone();
        let sync = self.sync.lock().map(|s| s.clone()).unwrap_or_default();
        StorageStatus {
            mode: self.repo.mode().name().to_string(),
            branch: self.repo.branch().to_string(),
            head,
            remote: match self.repo.mode() {
                GitMode::Remote { url, .. } => Some(redact_url(url)),
                GitMode::Local => None,
            },
            last_fetch_at: sync.last_fetch_at,
            last_error: sync.last_error,
            pending_drafts: self.db.count_pending_drafts().await.unwrap_or_default(),
        }
    }

    // ---- writing -------------------------------------------------------------

    /// Applies a change for an actor through the shared write path.
    pub async fn write(&self, actor: &Actor, op: Operation) -> Result<WriteOutcome> {
        if !actor.user.role.can_edit() {
            return Err(ServiceError::Forbidden);
        }
        self.current()?;
        let _guard = self.write_lock.lock().await;
        self.commit_operation(actor, &op, &[], None).await
    }

    /// Runs one operation; the caller holds the write lock.
    async fn commit_operation(
        &self,
        actor: &Actor,
        op: &Operation,
        resolutions: &[ConflictResolution],
        draft_id: Option<i64>,
    ) -> Result<WriteOutcome> {
        let mut blobs = HashMap::new();
        for id in required_blobs(op) {
            if is_object_id(&id)
                && let Some(text) = self.repo.show(&id).await?
            {
                blobs.insert(id, text);
            }
        }
        let blobs = Blobs(blobs);
        let remote = self.repo.mode().is_remote();
        let mut last_reason = String::new();
        for attempt in 0..MAX_ATTEMPTS {
            if remote {
                match self.fetch_and_reset().await {
                    Ok(()) => {}
                    Err(err) if attempt == 0 || err.is_transient() => {
                        return self.keep_draft(actor, op, draft_id, DraftStatus::Pending, err.to_string(), vec![], None).await;
                    }
                    Err(err) => return Err(err.into()),
                }
            }
            let snapshot = self.reload().await?;
            let applied: Applied = op.apply(&snapshot, &blobs, resolutions)?;
            if !applied.conflicts.is_empty() {
                let reason = "Überschneidung mit einer gleichzeitigen Änderung".to_string();
                return self
                    .keep_draft(
                        actor,
                        op,
                        draft_id,
                        DraftStatus::Conflict,
                        reason,
                        applied.conflicts.clone(),
                        applied.current_version.clone(),
                    )
                    .await;
            }
            let paths: Vec<String> = applied.files.iter().map(|(p, _)| p.clone()).collect();
            let before = snapshot.head.clone();
            if let Err(err) = self.repo.write_files(&applied.files) {
                self.repo.reset_to(&before).await.ok();
                return Err(err.into());
            }
            let commit = match self.repo.commit(&actor.author(), actor.source, &applied.message, &paths).await {
                Ok(Some(commit)) => commit,
                Ok(None) => {
                    if let Some(id) = draft_id {
                        self.db.delete_draft(id).await?;
                    }
                    return Ok(WriteOutcome::Unchanged);
                }
                Err(err) => {
                    self.repo.reset_to(&before).await.ok();
                    return Err(err.into());
                }
            };
            if remote {
                match self.repo.push().await {
                    Ok(()) => {}
                    Err(GitError::Rejected) => {
                        tracing::info!(attempt, "Push abgelehnt, neuer Versuch auf aktuellem Stand");
                        self.repo.reset_to(&before).await?;
                        last_reason = GitError::Rejected.to_string();
                        continue;
                    }
                    Err(err) => {
                        self.repo.reset_to(&before).await?;
                        self.reload().await?;
                        self.record_sync_error(&err);
                        return self.keep_draft(actor, op, draft_id, DraftStatus::Pending, err.to_string(), vec![], None).await;
                    }
                }
                self.record_sync_success();
            }
            self.reload().await?;
            if let Some(id) = draft_id {
                self.db.delete_draft(id).await?;
            }
            self.publish(vec![op.project().to_string()]);
            tracing::info!(
                user = %actor.user.username,
                source = actor.source.as_str(),
                project = op.project(),
                commit = %commit,
                "{}",
                applied.message
            );
            return Ok(WriteOutcome::Saved {
                commit,
                version: applied.version(),
                card_id: applied.card_id.clone(),
                merged: applied.merged,
            });
        }
        self.keep_draft(actor, op, draft_id, DraftStatus::Pending, last_reason, vec![], None).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn keep_draft(
        &self,
        actor: &Actor,
        op: &Operation,
        draft_id: Option<i64>,
        status: DraftStatus,
        reason: String,
        conflicts: Vec<scopeboard_core::model::FieldConflict>,
        current_version: Option<String>,
    ) -> Result<WriteOutcome> {
        let id = self.db.save_draft(draft_id, actor.user.id, op, actor.source, status, Some(reason.clone()), &conflicts).await?;
        self.publish(vec![op.project().to_string()]);
        Ok(match status {
            DraftStatus::Pending => WriteOutcome::Pending { draft_id: id, reason },
            DraftStatus::Conflict => WriteOutcome::Conflict { draft_id: id, conflicts, current_version },
        })
    }

    async fn fetch_and_reset(&self) -> std::result::Result<(), GitError> {
        match self.repo.fetch().await {
            Ok(()) => self.record_sync_success(),
            Err(err) => {
                self.record_sync_error(&err);
                return Err(err);
            }
        }
        if let Some(remote_head) = self.repo.remote_head().await?
            && self.repo.head().await? != remote_head
        {
            self.repo.reset_to_remote().await?;
        }
        Ok(())
    }

    fn record_sync_success(&self) {
        if let Ok(mut sync) = self.sync.lock() {
            sync.last_fetch_at = Some(db::now());
            sync.last_error = None;
        }
    }

    fn record_sync_error(&self, err: &GitError) {
        if let Ok(mut sync) = self.sync.lock() {
            sync.last_error = Some(err.to_string());
        }
    }

    /// Fetches the remote and retries pending drafts.
    pub async fn sync_once(&self) {
        if !self.db_ready.load(Ordering::SeqCst)
            && let Err(err) = self.init_database().await
        {
            tracing::debug!(error = %err, "Datenbank weiterhin nicht verfügbar");
        }
        if (!self.repo_ready() || !self.repo.dir().join(".git").is_dir())
            && let Err(err) = self.open_repo().await
        {
            tracing::debug!(error = %err, "Planungs-Repo weiterhin nicht verfügbar");
            return;
        }
        if self.repo.mode().is_remote() {
            let _guard = self.write_lock.lock().await;
            let before = self.snapshot.read().expect("snapshot lock").head.clone();
            match self.fetch_and_reset().await {
                Ok(()) => {
                    if let Ok(snapshot) = self.reload().await
                        && snapshot.head != before
                    {
                        tracing::info!(head = %snapshot.head, "Neuer Stand vom Remote übernommen");
                        self.publish(Vec::new());
                    }
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Abruf vom Remote fehlgeschlagen");
                    return;
                }
            }
        }
        self.retry_pending_drafts().await;
    }

    async fn retry_pending_drafts(&self) {
        let Ok(drafts) = self.db.drafts(None, Some(DraftStatus::Pending)).await else { return };
        for draft in drafts {
            let Ok(Some(user)) = self.db.user_by_id(draft.user_id).await else { continue };
            if user.disabled || !user.info.role.can_edit() {
                continue;
            }
            let actor = Actor { user: user.info, source: draft.source };
            let _guard = self.write_lock.lock().await;
            match self.commit_operation(&actor, &draft.operation, &[], Some(draft.summary.id)).await {
                Ok(WriteOutcome::Pending { .. }) => break,
                Ok(outcome) => tracing::info!(draft = draft.summary.id, ?outcome, "Entwurf erneut eingereicht"),
                Err(err) => {
                    tracing::warn!(draft = draft.summary.id, error = %err, "Entwurf kann nicht übernommen werden");
                    let _ = self
                        .db
                        .save_draft(
                            Some(draft.summary.id),
                            draft.user_id,
                            &draft.operation,
                            draft.source,
                            DraftStatus::Conflict,
                            Some(err.to_string()),
                            &[],
                        )
                        .await;
                }
            }
        }
    }

    /// Periodic synchronisation; returns never.
    pub async fn run_sync_loop(self: Arc<Self>) {
        let interval = self.config.fetch_interval;
        loop {
            let wait = if self.is_ready() { interval } else { interval.min(std::time::Duration::from_secs(15)) };
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.sync_notify.notified() => {}
            }
            self.sync_once().await;
        }
    }

    // ---- drafts --------------------------------------------------------------

    pub async fn drafts(&self, project: Option<&str>) -> Result<Vec<DraftSummary>> {
        Ok(self.db.drafts(project.map(str::to_string), None).await?.into_iter().map(|d| d.summary).collect())
    }

    async fn own_draft(&self, user: &UserInfo, id: i64) -> Result<db::Draft> {
        let draft = self.db.draft(id).await?.ok_or_else(|| ServiceError::NotFound("Den Entwurf gibt es nicht mehr.".into()))?;
        if draft.user_id != user.id && !user.role.is_admin() {
            return Err(ServiceError::Forbidden);
        }
        Ok(draft)
    }

    /// Submits a draft again, with choices for conflicting fields.
    pub async fn retry_draft(&self, user: &UserInfo, id: i64, resolutions: Vec<ConflictResolution>) -> Result<WriteOutcome> {
        if !user.role.can_edit() {
            return Err(ServiceError::Forbidden);
        }
        let draft = self.own_draft(user, id).await?;
        let owner = self.db.user_by_id(draft.user_id).await?.map(|u| u.info).unwrap_or_else(|| user.clone());
        let actor = Actor { user: owner, source: draft.source };
        self.current()?;
        let _guard = self.write_lock.lock().await;
        self.commit_operation(&actor, &draft.operation, &resolutions, Some(id)).await
    }

    pub async fn discard_draft(&self, user: &UserInfo, id: i64) -> Result<()> {
        let draft = self.own_draft(user, id).await?;
        self.db.delete_draft(draft.summary.id).await?;
        self.publish(vec![draft.summary.project]);
        Ok(())
    }

    /// The operation of a draft, for showing its content.
    pub async fn draft_operation(&self, user: &UserInfo, id: i64) -> Result<Operation> {
        Ok(self.own_draft(user, id).await?.operation)
    }

    // ---- accounts --------------------------------------------------------------

    fn client_keys(username: &str, client: &str) -> Vec<String> {
        vec![format!("user:{}", username.to_lowercase()), format!("client:{client}")]
    }

    /// Writes an entry to the access log. A failing log does not stop the
    /// action; it is reported in the application log instead.
    async fn audit(&self, event: AccessEvent, username: &str, actor: Option<&str>, client: &str, detail: &str) {
        let username: String = username.chars().take(100).collect();
        if let Err(err) = self.db.log_access(event, &username, actor, client, detail).await {
            tracing::error!(error = %err, event = event.as_str(), username, "Zugriffsprotokoll konnte nicht geschrieben werden");
        }
    }

    async fn open_session(&self, user: &UserInfo, client: &str, user_agent: &str) -> Result<String> {
        let token = auth::new_token("");
        let ttl = self.config.session_ttl.as_secs() as i64;
        self.db.create_session(auth::token_hash(&token), user.id, ttl, client.to_string(), short_agent(user_agent)).await?;
        self.db.touch_login(user.id).await?;
        Ok(token)
    }

    /// Checks credentials and opens a session. Returns the session token.
    pub async fn login(&self, username: &str, password: &str, client: &str, user_agent: &str) -> Result<(String, UserInfo)> {
        let username = username.trim();
        let keys = Self::client_keys(username, client);
        if let Some(wait) = self.throttle.blocked_for(&keys) {
            self.audit(AccessEvent::LoginBlocked, username, None, client, "").await;
            return Err(ServiceError::Throttled(wait.as_secs().max(1)));
        }
        let user = self.db.user_by_name(username.to_string()).await?;
        let failure = match &user {
            Some(user) if !user.disabled => (!auth::verify_password(password, &user.password_hash)).then_some("wrong_password"),
            Some(_) => {
                auth::dummy_verify(password);
                Some("account_locked")
            }
            None => {
                auth::dummy_verify(password);
                Some("unknown_account")
            }
        };
        if let Some(reason) = failure {
            self.throttle.failure(&keys);
            tracing::warn!(username, client, reason, "Anmeldung fehlgeschlagen");
            self.audit(AccessEvent::LoginFailed, username, None, client, reason).await;
            return Err(ServiceError::Invalid("Benutzername oder Passwort ist falsch.".into()));
        }
        self.throttle.success(&keys);
        let user = user.expect("valid implies user").info;
        let token = self.open_session(&user, client, user_agent).await?;
        tracing::info!(username = %user.username, "Angemeldet");
        self.audit(AccessEvent::Login, &user.username, None, client, "").await;
        Ok((token, user))
    }

    pub async fn logout(&self, token: &str, client: &str) -> Result<()> {
        if let Some(username) = self.db.delete_session(auth::token_hash(token)).await? {
            self.audit(AccessEvent::Logout, &username, None, client, "").await;
        }
        Ok(())
    }

    pub async fn session_user(&self, token: &str) -> Result<Option<UserInfo>> {
        if token.is_empty() || token.len() > 200 {
            return Ok(None);
        }
        Ok(self.db.session_user(auth::token_hash(token)).await?)
    }

    pub async fn api_token_user(&self, token: &str) -> Result<Option<UserInfo>> {
        if !token.starts_with(auth::API_TOKEN_PREFIX) || token.len() > 200 {
            return Ok(None);
        }
        Ok(self.db.api_token_user(auth::token_hash(token)).await?)
    }

    pub async fn change_own_password(
        &self,
        user: &UserInfo,
        current: &str,
        new: &str,
        session_token: Option<&str>,
        client: &str,
    ) -> Result<()> {
        let stored = self.db.user_by_id(user.id).await?.ok_or(ServiceError::Unauthorized)?;
        if !auth::verify_password(current, &stored.password_hash) {
            return Err(ServiceError::Invalid("Das aktuelle Passwort ist falsch.".into()));
        }
        auth::check_password_policy(new, &user.username).map_err(ServiceError::Invalid)?;
        let hash = auth::hash_password(new).map_err(ServiceError::Storage)?;
        self.db.set_password(user.id, hash).await?;
        // Other sessions end; the current one stays.
        self.db.delete_sessions_of(user.id, session_token.map(auth::token_hash)).await?;
        self.audit(AccessEvent::PasswordChanged, &user.username, None, client, "").await;
        Ok(())
    }

    /// Stores the preferred interface language of an account (`None`: browser).
    pub async fn set_language(&self, user: &UserInfo, language: Option<&str>) -> Result<()> {
        if let Some(lang) = language
            && !matches!(lang, "de" | "en")
        {
            return Err(ServiceError::Invalid(format!("Unbekannte Sprache `{lang}`.")));
        }
        self.db.set_language(user.id, language.map(str::to_string)).await?;
        Ok(())
    }

    pub async fn list_api_tokens(&self, user: &UserInfo) -> Result<Vec<ApiTokenSummary>> {
        Ok(self.db.list_api_tokens(user.id).await?)
    }

    /// Creates an API token and returns it once.
    pub async fn create_api_token(&self, user: &UserInfo, name: &str, client: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() || name.len() > 100 {
            return Err(ServiceError::Invalid("Der Token braucht einen Namen (höchstens 100 Zeichen).".into()));
        }
        let token = auth::new_token(auth::API_TOKEN_PREFIX);
        let prefix: String = token.chars().take(auth::API_TOKEN_PREFIX.len() + 6).collect();
        self.db.create_api_token(user.id, name.to_string(), prefix, auth::token_hash(&token)).await?;
        self.audit(AccessEvent::TokenCreated, &user.username, None, client, name).await;
        Ok(token)
    }

    pub async fn delete_api_token(&self, user: &UserInfo, id: i64, client: &str) -> Result<()> {
        match self.db.delete_api_token(user.id, id).await? {
            Some(name) => {
                self.audit(AccessEvent::TokenDeleted, &user.username, None, client, &name).await;
                Ok(())
            }
            None => Err(ServiceError::NotFound("Diesen Token gibt es nicht.".into())),
        }
    }

    // ---- sessions --------------------------------------------------------------

    /// Sessions of the signed-in account; the asking one is marked.
    pub async fn own_sessions(&self, user: &UserInfo, session_token: Option<&str>) -> Result<Vec<SessionInfo>> {
        Ok(self.db.list_sessions(user.id, session_token.map(auth::token_hash)).await?)
    }

    /// Ends one of the own sessions, or all others with `id = None`. The
    /// asking session ends by signing out, not here.
    pub async fn end_own_sessions(
        &self,
        user: &UserInfo,
        id: Option<i64>,
        session_token: Option<&str>,
        client: &str,
    ) -> Result<()> {
        let current = session_token.map(auth::token_hash);
        let ended = match id {
            Some(id) => {
                let sessions = self.db.list_sessions(user.id, current).await?;
                match sessions.iter().find(|s| s.id == id) {
                    None => return Err(ServiceError::NotFound("Diese Sitzung gibt es nicht mehr.".into())),
                    Some(s) if s.current => {
                        return Err(ServiceError::Invalid("Die aktuelle Sitzung endet mit dem Abmelden.".into()));
                    }
                    Some(_) => u64::from(self.db.delete_session_of(user.id, id).await?),
                }
            }
            None => self.db.delete_sessions_of(user.id, current).await?,
        };
        if ended > 0 {
            self.audit(AccessEvent::SessionsEnded, &user.username, None, client, &ended.to_string()).await;
        }
        Ok(())
    }

    pub async fn user_sessions(&self, admin: &UserInfo, id: i64) -> Result<Vec<SessionInfo>> {
        Self::require_admin(admin)?;
        Ok(self.db.list_sessions(id, None).await?)
    }

    /// Ends one session of an account, or all of them with `session = None`.
    pub async fn end_user_sessions(&self, admin: &UserInfo, id: i64, session: Option<i64>, client: &str) -> Result<()> {
        Self::require_admin(admin)?;
        let target = self.db.user_by_id(id).await?.ok_or_else(|| ServiceError::NotFound("Unbekanntes Konto.".into()))?;
        let ended = match session {
            Some(session) => u64::from(self.db.delete_session_of(id, session).await?),
            None => self.db.delete_sessions_of(id, None).await?,
        };
        if ended > 0 {
            let detail = ended.to_string();
            self.audit(AccessEvent::SessionsEnded, &target.info.username, Some(&admin.username), client, &detail).await;
        }
        Ok(())
    }

    // ---- access log and system -------------------------------------------------

    fn log_bounds(query: &AccessLogQuery) -> Result<(Option<i64>, Option<i64>)> {
        let parse = |value: &Option<String>| -> Result<Option<i64>> {
            match value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                None => Ok(None),
                Some(date) => date_to_epoch(date)
                    .map(Some)
                    .ok_or_else(|| ServiceError::Invalid(format!("Ungültiges Datum `{date}`, erwartet JJJJ-MM-TT."))),
            }
        };
        // The end date counts as a whole day.
        Ok((parse(&query.from)?, parse(&query.to)?.map(|t| t + 86_400)))
    }

    fn log_username(query: &AccessLogQuery) -> Option<String> {
        query.username.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
    }

    pub async fn access_log(&self, admin: &UserInfo, query: &AccessLogQuery) -> Result<AccessLogPage> {
        Self::require_admin(admin)?;
        let (from, until) = Self::log_bounds(query)?;
        let mut entries =
            self.db.access_log(from, until, Self::log_username(query), query.event, query.before_id, LOG_PAGE_SIZE + 1).await?;
        let more = entries.len() as i64 > LOG_PAGE_SIZE;
        entries.truncate(LOG_PAGE_SIZE as usize);
        Ok(AccessLogPage { entries, more })
    }

    /// All entries matching the filter, for the CSV export.
    pub async fn access_log_export(&self, admin: &UserInfo, query: &AccessLogQuery) -> Result<Vec<AccessLogEntry>> {
        Self::require_admin(admin)?;
        let (from, until) = Self::log_bounds(query)?;
        Ok(self.db.access_log(from, until, Self::log_username(query), query.event, None, LOG_EXPORT_LIMIT).await?)
    }

    pub async fn log_retention_days(&self) -> Result<u32> {
        let stored = self.db.setting(LOG_RETENTION_KEY).await?;
        Ok(stored
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|d| (1..=MAX_LOG_RETENTION_DAYS).contains(d))
            .unwrap_or(DEFAULT_LOG_RETENTION_DAYS))
    }

    pub async fn set_log_retention_days(&self, admin: &UserInfo, days: u32) -> Result<()> {
        Self::require_admin(admin)?;
        if !(1..=MAX_LOG_RETENTION_DAYS).contains(&days) {
            return Err(ServiceError::Invalid(format!(
                "Die Aufbewahrung muss zwischen 1 und {MAX_LOG_RETENTION_DAYS} Tagen liegen."
            )));
        }
        self.db.set_setting(LOG_RETENTION_KEY, &days.to_string()).await?;
        tracing::info!(days, username = %admin.username, "Aufbewahrung des Zugriffsprotokolls geändert");
        Ok(())
    }

    pub async fn system_info(&self, admin: &UserInfo) -> Result<SystemInfo> {
        Self::require_admin(admin)?;
        let storage = self.storage_status().await;
        let database_ok = self.database_ok().await;
        let (schema_version, postgres_version) = self.db.versions().await.unwrap_or_default();
        let dir = self.repo.dir().to_path_buf();
        let repo_size = tokio::task::spawn_blocking(move || dir_size(&dir)).await.unwrap_or_default();
        Ok(SystemInfo {
            version: env!("CARGO_PKG_VERSION").to_string(),
            storage,
            database_ok,
            schema_version,
            postgres_version,
            database_size: self.db.database_size().await,
            repo_size,
            accounts: self.db.count_users().await.unwrap_or_default() as u32,
            active_sessions: self.db.count_active_sessions().await.unwrap_or_default(),
            log_entries: self.db.count_access_log().await.unwrap_or_default(),
            log_retention_days: self.log_retention_days().await.unwrap_or(DEFAULT_LOG_RETENTION_DAYS),
        })
    }

    /// Removes expired sessions and access log entries past their retention.
    pub async fn maintenance_once(&self) {
        if !self.db_ready.load(Ordering::SeqCst) {
            return;
        }
        match self.db.delete_expired_sessions().await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "Abgelaufene Sitzungen entfernt"),
            Err(err) => tracing::warn!(error = %err, "Abgelaufene Sitzungen konnten nicht entfernt werden"),
        }
        let days = self.log_retention_days().await.unwrap_or(DEFAULT_LOG_RETENTION_DAYS);
        match self.db.prune_access_log(days).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, days, "Alte Einträge des Zugriffsprotokolls entfernt"),
            Err(err) => tracing::warn!(error = %err, "Zugriffsprotokoll konnte nicht aufgeräumt werden"),
        }
    }

    /// Hourly housekeeping; returns never.
    pub async fn run_maintenance_loop(self: Arc<Self>) {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            self.maintenance_once().await;
            tokio::time::sleep(std::time::Duration::from_secs(59 * 60)).await;
        }
    }

    fn require_admin(user: &UserInfo) -> Result<()> {
        if user.role.is_admin() { Ok(()) } else { Err(ServiceError::Forbidden) }
    }

    pub async fn list_users(&self, admin: &UserInfo) -> Result<Vec<AccountSummary>> {
        Self::require_admin(admin)?;
        Ok(self.db.list_users().await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_user(
        &self,
        admin: Option<&UserInfo>,
        username: &str,
        display_name: &str,
        email: &str,
        password: &str,
        role: Role,
        client: &str,
    ) -> Result<i64> {
        if let Some(admin) = admin {
            Self::require_admin(admin)?;
        }
        let username = username.trim();
        auth::check_username(username).map_err(ServiceError::Invalid)?;
        auth::check_password_policy(password, username).map_err(ServiceError::Invalid)?;
        if self.db.user_by_name(username.to_string()).await?.is_some() {
            return Err(ServiceError::Invalid(format!("Das Konto `{username}` existiert bereits.")));
        }
        let display_name = display_name.trim();
        let display_name = if display_name.is_empty() { username } else { display_name };
        let hash = auth::hash_password(password).map_err(ServiceError::Storage)?;
        let id =
            self.db.create_user(username.to_string(), display_name.to_string(), email.trim().to_string(), hash, role).await?;
        let actor = admin.map(|a| a.username.as_str());
        self.audit(AccessEvent::AccountCreated, username, actor, client, role.as_str()).await;
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_user(
        &self,
        admin: &UserInfo,
        id: i64,
        display_name: &str,
        email: &str,
        role: Role,
        disabled: bool,
        client: &str,
    ) -> Result<()> {
        Self::require_admin(admin)?;
        let target = self.db.user_by_id(id).await?.ok_or_else(|| ServiceError::NotFound("Unbekanntes Konto.".into()))?;
        let loses_admin = target.info.role.is_admin() && !target.disabled && (!role.is_admin() || disabled);
        if loses_admin && self.db.count_active_admins().await? <= 1 {
            return Err(ServiceError::Invalid("Das letzte aktive Admin-Konto muss erhalten bleiben.".into()));
        }
        let display_name = display_name.trim();
        let display_name = if display_name.is_empty() { target.info.username.as_str() } else { display_name };
        self.db.update_user(id, display_name.to_string(), email.trim().to_string(), role, disabled).await?;
        let (name, actor) = (target.info.username.as_str(), Some(admin.username.as_str()));
        if target.info.role != role {
            let detail = format!("{} → {}", target.info.role.as_str(), role.as_str());
            self.audit(AccessEvent::RoleChanged, name, actor, client, &detail).await;
        }
        if target.disabled != disabled {
            let event = if disabled { AccessEvent::AccountLocked } else { AccessEvent::AccountUnlocked };
            self.audit(event, name, actor, client, "").await;
        }
        Ok(())
    }

    pub async fn reset_password(&self, admin: Option<&UserInfo>, id: i64, password: &str, client: &str) -> Result<()> {
        if let Some(admin) = admin {
            Self::require_admin(admin)?;
        }
        let target = self.db.user_by_id(id).await?.ok_or_else(|| ServiceError::NotFound("Unbekanntes Konto.".into()))?;
        auth::check_password_policy(password, &target.info.username).map_err(ServiceError::Invalid)?;
        let hash = auth::hash_password(password).map_err(ServiceError::Storage)?;
        self.db.set_password(id, hash).await?;
        self.db.delete_sessions_of(id, None).await?;
        let actor = admin.map(|a| a.username.as_str());
        self.audit(AccessEvent::PasswordReset, &target.info.username, actor, client, "").await;
        Ok(())
    }

    pub async fn delete_user(&self, admin: &UserInfo, id: i64, client: &str) -> Result<()> {
        Self::require_admin(admin)?;
        if admin.id == id {
            return Err(ServiceError::Invalid("Das eigene Konto kann nicht gelöscht werden.".into()));
        }
        let target = self.db.user_by_id(id).await?.ok_or_else(|| ServiceError::NotFound("Unbekanntes Konto.".into()))?;
        if target.info.role.is_admin() && !target.disabled && self.db.count_active_admins().await? <= 1 {
            return Err(ServiceError::Invalid("Das letzte aktive Admin-Konto muss erhalten bleiben.".into()));
        }
        self.db.delete_user(id).await?;
        self.audit(AccessEvent::AccountDeleted, &target.info.username, Some(&admin.username), client, "").await;
        Ok(())
    }
}

/// Convenience constructors for common operations.
pub mod change {
    use super::*;
    use scopeboard_core::model::{CardInput, CardPatch};

    pub fn update_card(project: &str, card: &str, base_version: &str, input: CardInput) -> Operation {
        Operation::UpdateCard {
            project: project.into(),
            card: card.into(),
            base_version: base_version.into(),
            change: CardChange::Full(input),
        }
    }

    pub fn patch_card(project: &str, card: &str, base_version: &str, patch: CardPatch) -> Operation {
        Operation::UpdateCard {
            project: project.into(),
            card: card.into(),
            base_version: base_version.into(),
            change: CardChange::Patch(patch),
        }
    }
}
