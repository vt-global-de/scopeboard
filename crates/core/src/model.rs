//! Data exchanged between the server, the browser and API clients.

use serde::{Deserialize, Serialize};

/// Role of an account. Roles are ordered by their permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Viewer,
    Editor,
    Admin,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Editor => "editor",
            Role::Admin => "admin",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "viewer" => Some(Role::Viewer),
            "editor" => Some(Role::Editor),
            "admin" => Some(Role::Admin),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Viewer => "Lesen",
            Role::Editor => "Bearbeiten",
            Role::Admin => "Administration",
        }
    }

    pub fn can_edit(self) -> bool {
        self >= Role::Editor
    }

    pub fn is_admin(self) -> bool {
        self == Role::Admin
    }
}

/// Where a change came from. Stored as commit trailer `Scopeboard-Source`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSource {
    Web,
    Api,
    Vscode,
    Ai,
    Import,
    System,
}

impl ChangeSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeSource::Web => "web",
            ChangeSource::Api => "api",
            ChangeSource::Vscode => "vscode",
            ChangeSource::Ai => "ai",
            ChangeSource::Import => "import",
            ChangeSource::System => "system",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "web" | "dashboard" => Some(ChangeSource::Web),
            "api" => Some(ChangeSource::Api),
            "vscode" | "vs-code" | "editor" => Some(ChangeSource::Vscode),
            "ai" | "ki" | "mcp" => Some(ChangeSource::Ai),
            "import" => Some(ChangeSource::Import),
            "system" => Some(ChangeSource::System),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ChangeSource::Web => "Dashboard",
            ChangeSource::Api => "API",
            ChangeSource::Vscode => "VS Code",
            ChangeSource::Ai => "KI-Werkzeug",
            ChangeSource::Import => "Import",
            ChangeSource::System => "System",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserInfo {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub email: String,
    pub role: Role,
    /// Preferred interface language (`de`, `en`); `None` follows the browser.
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountSummary {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub email: String,
    pub role: Role,
    pub disabled: bool,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
    /// Browser sessions that have not expired.
    #[serde(default)]
    pub active_sessions: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApiTokenSummary {
    pub id: i64,
    pub name: String,
    pub prefix: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

/// A browser session of an account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: i64,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub expires_at: i64,
    /// Client address at sign-in.
    pub client: String,
    /// `User-Agent` of the browser at sign-in.
    pub user_agent: String,
    /// The session of the request that asked.
    pub current: bool,
}

/// What the access log records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessEvent {
    Login,
    LoginFailed,
    LoginBlocked,
    Logout,
    Setup,
    SetupFailed,
    AccountCreated,
    AccountLocked,
    AccountUnlocked,
    AccountDeleted,
    RoleChanged,
    PasswordChanged,
    PasswordReset,
    SessionsEnded,
    TokenCreated,
    TokenDeleted,
}

impl AccessEvent {
    pub const ALL: [AccessEvent; 16] = [
        AccessEvent::Login,
        AccessEvent::LoginFailed,
        AccessEvent::LoginBlocked,
        AccessEvent::Logout,
        AccessEvent::Setup,
        AccessEvent::SetupFailed,
        AccessEvent::AccountCreated,
        AccessEvent::AccountLocked,
        AccessEvent::AccountUnlocked,
        AccessEvent::AccountDeleted,
        AccessEvent::RoleChanged,
        AccessEvent::PasswordChanged,
        AccessEvent::PasswordReset,
        AccessEvent::SessionsEnded,
        AccessEvent::TokenCreated,
        AccessEvent::TokenDeleted,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AccessEvent::Login => "login",
            AccessEvent::LoginFailed => "login_failed",
            AccessEvent::LoginBlocked => "login_blocked",
            AccessEvent::Logout => "logout",
            AccessEvent::Setup => "setup",
            AccessEvent::SetupFailed => "setup_failed",
            AccessEvent::AccountCreated => "account_created",
            AccessEvent::AccountLocked => "account_locked",
            AccessEvent::AccountUnlocked => "account_unlocked",
            AccessEvent::AccountDeleted => "account_deleted",
            AccessEvent::RoleChanged => "role_changed",
            AccessEvent::PasswordChanged => "password_changed",
            AccessEvent::PasswordReset => "password_reset",
            AccessEvent::SessionsEnded => "sessions_ended",
            AccessEvent::TokenCreated => "token_created",
            AccessEvent::TokenDeleted => "token_deleted",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.as_str() == value)
    }

    /// Refused attempts; everything else is a completed action.
    pub fn is_failure(self) -> bool {
        matches!(self, AccessEvent::LoginFailed | AccessEvent::LoginBlocked | AccessEvent::SetupFailed)
    }
}

/// One entry of the access log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessLogEntry {
    pub id: i64,
    pub at: i64,
    pub event: AccessEvent,
    /// Account concerned; for failed sign-ins the name that was tried.
    pub username: String,
    /// Account that acted on someone else (administration), if any.
    pub actor: Option<String>,
    pub client: String,
    /// Event details, e.g. the new role or the name of a token.
    pub detail: String,
}

/// Filter of the access log. Dates are `YYYY-MM-DD` (UTC), both inclusive.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccessLogQuery {
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub event: Option<AccessEvent>,
    /// Only entries older than this id, for loading further pages.
    #[serde(default)]
    pub before_id: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccessLogPage {
    pub entries: Vec<AccessLogEntry>,
    /// Further, older entries match the filter.
    pub more: bool,
}

/// Overview for the system page of the administration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemInfo {
    pub version: String,
    pub storage: StorageStatus,
    pub database_ok: bool,
    pub schema_version: i32,
    pub postgres_version: String,
    /// Size of the database in bytes, if the account may read it.
    pub database_size: Option<i64>,
    /// Disk usage of the planning repository clone in bytes.
    pub repo_size: u64,
    pub accounts: u32,
    pub active_sessions: u32,
    pub log_entries: i64,
    pub log_retention_days: u32,
}

/// Unix time of the start of a `YYYY-MM-DD` day (UTC).
pub fn date_to_epoch(date: &str) -> Option<i64> {
    let mut parts = date.trim().splitn(3, '-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1970..=9999).contains(&year) {
        return None;
    }
    // Days from civil (H. Hinnant).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * 86_400)
}

/// State of the Git storage shown in the interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StorageStatus {
    /// `local` or `remote`.
    pub mode: String,
    pub branch: String,
    /// Commit id of the confirmed state.
    pub head: String,
    /// Remote URL without credentials (remote mode only).
    pub remote: Option<String>,
    /// Unix time of the last successful fetch (remote mode only).
    pub last_fetch_at: Option<i64>,
    /// Last synchronisation error, if the remote is currently unavailable.
    pub last_error: Option<String>,
    pub pending_drafts: u32,
}

/// Standard columns: id, German name, English name. New boards get them with
/// the German names; the interface shows them in its own language as long as
/// a column keeps one of its standard names.
pub const STANDARD_COLUMNS: [(&str, &str, &str); 5] = [
    ("backlog", "Backlog", "Backlog"),
    ("todo", "Bereit", "Ready"),
    ("in_progress", "In Arbeit", "In progress"),
    ("review", "Prüfung", "Review"),
    ("done", "Erledigt", "Done"),
];

/// German and English name of a standard column that still carries one of
/// them; `None` for renamed or custom columns.
pub fn standard_column_names(id: &str, name: &str) -> Option<(&'static str, &'static str)> {
    let name = name.trim();
    STANDARD_COLUMNS.iter().find(|(sid, de, en)| *sid == id && (name == *de || name == *en)).map(|(_, de, en)| (*de, *en))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnDef {
    pub id: String,
    pub name: String,
    /// Optional work-in-progress limit.
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepoLink {
    /// Remote as written in `board.yml`.
    pub remote: String,
    /// Normalised remote (`host/path`), used for matching.
    pub normalized: Option<String>,
    /// Optional path of the former plan inside the code repository.
    pub path: Option<String>,
    /// Browser URL of the repository if it can be derived from the remote.
    pub web_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnCount {
    pub id: String,
    pub name: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub slug: String,
    pub name: String,
    pub key: String,
    pub description: String,
    pub columns: Vec<ColumnCount>,
    pub total: u32,
    pub done: u32,
    pub repos: Vec<RepoLink>,
    pub last_change: Option<CommitInfo>,
    pub problems: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Checklist {
    pub done: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardSummary {
    pub id: String,
    pub title: String,
    pub status: String,
    pub order: f64,
    pub labels: Vec<String>,
    pub checklist: Checklist,
    /// First line of the section "Nächster Schritt", if present.
    pub next_step: Option<String>,
    /// Git blob id of the card file.
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardView {
    pub slug: String,
    pub name: String,
    pub key: String,
    pub description: String,
    pub columns: Vec<ColumnDef>,
    /// Status of cards counted as done.
    pub done_status: String,
    pub cards: Vec<CardSummary>,
    pub repos: Vec<RepoLink>,
    /// Blob id of `board.yml`.
    pub board_version: String,
    /// Commit the view was read from.
    pub head: String,
    /// Files of the project that could not be read.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardDetail {
    pub project: String,
    pub id: String,
    pub title: String,
    pub status: String,
    pub order: f64,
    pub labels: Vec<String>,
    pub body: String,
    /// Further front matter keys as YAML, preserved on save.
    pub extra: String,
    pub version: String,
    pub path: String,
    pub head: String,
}

/// Content of a card as edited by a client.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CardInput {
    pub title: String,
    pub status: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub body: String,
    /// Position inside the column. Omitted: keep the current position, or
    /// append for new cards.
    #[serde(default)]
    pub order: Option<f64>,
}

/// A partial card change. Fields left out stay as they are.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CardPatch {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub labels: Option<Vec<String>>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub order: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentView {
    pub project: String,
    pub content: String,
    pub version: String,
    pub head: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardSettings {
    pub name: String,
    pub key: String,
    pub description: String,
    pub columns: Vec<ColumnDef>,
    pub done_status: String,
    pub repos: Vec<RepoSetting>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepoSetting {
    pub remote: String,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewProject {
    pub name: String,
    pub slug: String,
    pub key: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub repos: Vec<RepoSetting>,
    /// Initial content of `SCOPE.md`. Empty: a template is used.
    #[serde(default)]
    pub scope: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommitInfo {
    pub id: String,
    pub short_id: String,
    pub author: String,
    pub email: String,
    /// Unix time in seconds.
    pub time: i64,
    pub summary: String,
    pub source: Option<ChangeSource>,
    pub files: Vec<String>,
}

/// One version of a card in its history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardRevision {
    pub commit: CommitInfo,
    /// Blob id of the card at this commit; `None` if the card was deleted.
    pub version: Option<String>,
}

/// A conflicting field of a three-way merge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldConflict {
    /// Technical name, for example `status` or `section:Nächster Schritt`.
    pub field: String,
    /// Label for the interface.
    pub label: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
}

/// Which side wins a conflicting field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeSide {
    Ours,
    Theirs,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConflictResolution {
    pub field: String,
    pub side: MergeSide,
}

/// Result of a write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum WriteOutcome {
    /// The change is part of the shared branch.
    Saved {
        commit: String,
        /// New blob id of the changed document, if a single document changed.
        version: Option<String>,
        /// Id of a created card.
        card_id: Option<String>,
        /// The change was merged with a concurrent change.
        merged: bool,
    },
    /// The change is kept as draft because the remote is unavailable or
    /// rejected the push.
    Pending { draft_id: i64, reason: String },
    /// The change overlaps with a concurrent change and is kept as draft.
    Conflict {
        draft_id: i64,
        conflicts: Vec<FieldConflict>,
        /// Version of the current document.
        current_version: Option<String>,
    },
    /// Nothing changed.
    Unchanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftStatus {
    Pending,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DraftSummary {
    pub id: i64,
    pub project: String,
    pub target: Option<String>,
    pub description: String,
    pub status: DraftStatus,
    pub reason: Option<String>,
    pub conflicts: Vec<FieldConflict>,
    pub username: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Change notification pushed to browsers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeEvent {
    pub head: String,
    /// Projects touched by the change; empty if unknown.
    pub projects: Vec<String>,
}

/// Preview of a Markdown import.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportPreview {
    pub scope: String,
    pub cards: Vec<ImportedCard>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportedCard {
    pub title: String,
    pub status: String,
    pub labels: Vec<String>,
    pub body: String,
}

/// Context of a project for an AI session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectContext {
    pub project: String,
    pub head: String,
    /// Scope, open cards and recent decisions as one Markdown document.
    pub markdown: String,
}

/// A Unix time as ISO 8601 in UTC, e.g. `2026-12-13T14:05:00Z`.
pub fn format_iso(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Civil from days (H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, (rest % 3600) / 60, rest % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(date_to_epoch("1970-01-01"), Some(0));
        assert_eq!(date_to_epoch("2000-02-29"), Some(951_782_400));
        assert_eq!(date_to_epoch("2026-12-13"), Some(1_797_120_000));
        assert_eq!(date_to_epoch("2026-13-01"), None);
        assert_eq!(date_to_epoch("gestern"), None);
        assert_eq!(date_to_epoch(""), None);
        assert_eq!(format_iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_iso(1_797_170_707), "2026-12-13T14:05:07Z");
        assert_eq!(format_iso(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn access_events() {
        for event in AccessEvent::ALL {
            assert_eq!(AccessEvent::parse(event.as_str()), Some(event));
        }
        assert!(AccessEvent::LoginFailed.is_failure());
        assert!(!AccessEvent::Login.is_failure());
        assert_eq!(serde_json::to_string(&AccessEvent::RoleChanged).unwrap(), "\"role_changed\"");
    }
}
