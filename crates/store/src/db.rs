//! PostgreSQL database for accounts, sessions, API tokens, drafts, the access
//! log and a few settings.
//!
//! Plans never live here: the database only holds application state that
//! does not belong into the planning repository.

use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod, Transaction};
use scopeboard_core::model::{
    AccessEvent, AccessLogEntry, AccountSummary, ApiTokenSummary, ChangeSource, DraftStatus, DraftSummary, FieldConflict, Role,
    SessionInfo, UserInfo,
};
use tokio_postgres::{NoTls, Row};

use crate::ops::Operation;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("Datenbankfehler: {0}")]
    Postgres(#[from] tokio_postgres::Error),
    #[error("Datenbank nicht erreichbar: {0}")]
    Pool(String),
    #[error("Datenbankfehler: {0}")]
    Other(String),
    #[error("Unbekanntes Konto.")]
    UnknownUser,
    #[error("Das letzte aktive Admin-Konto muss erhalten bleiben.")]
    LastActiveAdmin,
}

impl DbError {
    /// Violation of a unique constraint.
    pub fn is_unique_violation(&self) -> bool {
        matches!(self, DbError::Postgres(e) if e.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION))
    }
}

impl From<deadpool_postgres::PoolError> for DbError {
    fn from(err: deadpool_postgres::PoolError) -> Self {
        DbError::Pool(err.to_string())
    }
}

/// Schema migrations, applied in order and recorded in `schema_migrations`.
const MIGRATIONS: &[&str] = &[
    // 1: accounts, sessions, API tokens and drafts
    "CREATE TABLE users (
        id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
        username TEXT NOT NULL,
        display_name TEXT NOT NULL,
        email TEXT NOT NULL DEFAULT '',
        password_hash TEXT NOT NULL,
        role TEXT NOT NULL CHECK (role IN ('viewer', 'editor', 'admin')),
        disabled BOOLEAN NOT NULL DEFAULT FALSE,
        created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
        last_login_at TIMESTAMPTZ
    );
    CREATE UNIQUE INDEX users_username_key ON users (lower(username));
    CREATE TABLE sessions (
        token_hash TEXT PRIMARY KEY,
        user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
        expires_at TIMESTAMPTZ NOT NULL,
        last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now()
    );
    CREATE INDEX sessions_user_idx ON sessions (user_id);
    CREATE INDEX sessions_expires_idx ON sessions (expires_at);
    CREATE TABLE api_tokens (
        id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
        user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        prefix TEXT NOT NULL,
        token_hash TEXT NOT NULL UNIQUE,
        created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
        last_used_at TIMESTAMPTZ
    );
    CREATE TABLE drafts (
        id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
        user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        project TEXT NOT NULL,
        target TEXT,
        description TEXT NOT NULL,
        operation JSONB NOT NULL,
        source TEXT NOT NULL,
        status TEXT NOT NULL CHECK (status IN ('pending', 'conflict')),
        reason TEXT,
        conflicts JSONB NOT NULL DEFAULT '[]'::jsonb,
        created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
        updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
    );
    CREATE INDEX drafts_project_idx ON drafts (project);
    CREATE INDEX drafts_status_idx ON drafts (status);",
    // 2: preferred interface language per account
    "ALTER TABLE users ADD COLUMN language TEXT CHECK (language IN ('de', 'en'));",
    // 3: session details, access log, settings. The log keeps usernames as
    // text so that its entries outlive deleted accounts.
    "ALTER TABLE sessions ADD COLUMN id BIGINT GENERATED ALWAYS AS IDENTITY;
    CREATE UNIQUE INDEX sessions_id_key ON sessions (id);
    ALTER TABLE sessions ADD COLUMN client TEXT NOT NULL DEFAULT '';
    ALTER TABLE sessions ADD COLUMN user_agent TEXT NOT NULL DEFAULT '';
    CREATE TABLE access_log (
        id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
        at TIMESTAMPTZ NOT NULL DEFAULT now(),
        event TEXT NOT NULL,
        username TEXT NOT NULL DEFAULT '',
        actor TEXT,
        client TEXT NOT NULL DEFAULT '',
        detail TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX access_log_at_idx ON access_log (at);
    CREATE INDEX access_log_user_idx ON access_log (lower(username), id);
    CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
];

/// Number of the newest migration.
pub const SCHEMA_VERSION: i32 = MIGRATIONS.len() as i32;

/// Arbitrary but fixed key for the migration advisory lock.
const MIGRATION_LOCK: i64 = 0x5c09_eb0a_7d00_0001;
const SETUP_LOCK: i64 = 0x5c09_eb0a_7d00_0002;
const USER_ADMIN_LOCK: i64 = 0x5c09_eb0a_7d00_0003;

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or_default()
}

/// Unix seconds of a timestamp column.
fn epoch(column: &str) -> String {
    format!("extract(epoch FROM {column})::bigint")
}

#[derive(Clone)]
pub struct Db {
    pool: Pool,
}

/// Stored user with password hash, for authentication.
#[derive(Debug, Clone)]
pub struct StoredUser {
    pub info: UserInfo,
    pub password_hash: String,
    pub disabled: bool,
}

/// A stored draft with its operation.
#[derive(Debug, Clone)]
pub struct Draft {
    pub summary: DraftSummary,
    pub user_id: i64,
    pub operation: Operation,
    pub source: ChangeSource,
}

fn role_of(value: &str) -> Role {
    Role::parse(value).unwrap_or(Role::Viewer)
}

fn status_text(status: DraftStatus) -> &'static str {
    match status {
        DraftStatus::Pending => "pending",
        DraftStatus::Conflict => "conflict",
    }
}

const USER_COLUMNS: &str = "id, username, display_name, email, role, language, password_hash, disabled";

fn stored_user(row: &Row) -> StoredUser {
    StoredUser {
        info: UserInfo {
            id: row.get("id"),
            username: row.get("username"),
            display_name: row.get("display_name"),
            email: row.get("email"),
            role: role_of(row.get("role")),
            language: row.get("language"),
        },
        password_hash: row.get("password_hash"),
        disabled: row.get("disabled"),
    }
}

fn user_info(row: &Row) -> UserInfo {
    UserInfo {
        id: row.get("id"),
        username: row.get("username"),
        display_name: row.get("display_name"),
        email: row.get("email"),
        role: role_of(row.get("role")),
        language: row.get("language"),
    }
}

impl Db {
    /// Creates the connection pool. Connections are opened on first use, so
    /// this succeeds while the database is still starting.
    pub fn connect(url: &str, schema: Option<&str>) -> Result<Self, DbError> {
        let mut config: tokio_postgres::Config = url.parse().map_err(|e: tokio_postgres::Error| DbError::Other(e.to_string()))?;
        config.application_name("scopeboard");
        config.connect_timeout(std::time::Duration::from_secs(5));
        if let Some(schema) = schema {
            if !schema.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') || schema.is_empty() {
                return Err(DbError::Other("Ungültiger Schema-Name.".into()));
            }
            config.options(format!("-c search_path={schema}"));
        }
        let manager = Manager::from_config(config, NoTls, ManagerConfig { recycling_method: RecyclingMethod::Fast });
        let pool = Pool::builder(manager)
            .max_size(16)
            .wait_timeout(Some(std::time::Duration::from_secs(10)))
            .create_timeout(Some(std::time::Duration::from_secs(10)))
            .runtime(deadpool_postgres::Runtime::Tokio1)
            .build()
            .map_err(|e| DbError::Pool(e.to_string()))?;
        Ok(Db { pool })
    }

    async fn client(&self) -> Result<deadpool_postgres::Object, DbError> {
        Ok(self.pool.get().await?)
    }

    /// Applies pending migrations. Several instances may start at once; an
    /// advisory lock serialises them.
    pub async fn migrate(&self) -> Result<(), DbError> {
        let mut client = self.client().await?;
        let tx = client.transaction().await?;
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&MIGRATION_LOCK]).await?;
        tx.batch_execute(
            "CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, applied_at TIMESTAMPTZ NOT NULL DEFAULT now())",
        )
        .await?;
        let current: i32 = tx.query_one("SELECT COALESCE(MAX(version), 0) FROM schema_migrations", &[]).await?.get(0);
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
            let version = index as i32 + 1;
            tx.batch_execute(sql).await?;
            tx.execute("INSERT INTO schema_migrations (version) VALUES ($1)", &[&version]).await?;
            tracing::info!(version, "Datenbank-Migration angewendet");
        }
        tx.commit().await?;
        Ok(())
    }

    /// Checks that the database answers.
    pub async fn ping(&self) -> Result<(), DbError> {
        self.client().await?.execute("SELECT 1", &[]).await?;
        Ok(())
    }

    // ---- users -------------------------------------------------------------

    pub async fn count_users(&self) -> Result<i64, DbError> {
        Ok(self.client().await?.query_one("SELECT COUNT(*) FROM users", &[]).await?.get(0))
    }

    async fn user_for_change(tx: &Transaction<'_>, id: i64, removes_admin: bool) -> Result<StoredUser, DbError> {
        // Check and change under the same lock, including across server processes.
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&USER_ADMIN_LOCK]).await?;
        let sql = format!("SELECT {USER_COLUMNS} FROM users WHERE id = $1");
        let row = tx.query_opt(&sql, &[&id]).await?.ok_or(DbError::UnknownUser)?;
        let user = stored_user(&row);
        if removes_admin && user.info.role.is_admin() && !user.disabled {
            let count: i64 = tx.query_one("SELECT COUNT(*) FROM users WHERE role = 'admin' AND NOT disabled", &[]).await?.get(0);
            if count <= 1 {
                return Err(DbError::LastActiveAdmin);
            }
        }
        Ok(user)
    }

    pub async fn create_user(
        &self,
        username: String,
        display_name: String,
        email: String,
        password_hash: String,
        role: Role,
    ) -> Result<i64, DbError> {
        Ok(self
            .client()
            .await?
            .query_one(
                "INSERT INTO users (username, display_name, email, password_hash, role) VALUES ($1, $2, $3, $4, $5) RETURNING id",
                &[&username, &display_name, &email, &password_hash, &role.as_str()],
            )
            .await?
            .get(0))
    }

    /// Creates the first admin account, but only while no account exists.
    /// Returns `None` if another account got there first.
    pub async fn create_first_admin(
        &self,
        username: String,
        display_name: String,
        password_hash: String,
    ) -> Result<Option<i64>, DbError> {
        let mut client = self.client().await?;
        let tx = client.transaction().await?;
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&SETUP_LOCK]).await?;
        let row = tx
            .query_opt(
                "INSERT INTO users (username, display_name, email, password_hash, role) \
                 SELECT $1, $2, '', $3, 'admin' WHERE NOT EXISTS (SELECT 1 FROM users) RETURNING id",
                &[&username, &display_name, &password_hash],
            )
            .await?;
        tx.commit().await?;
        Ok(row.map(|r| r.get(0)))
    }

    pub async fn user_by_name(&self, username: String) -> Result<Option<StoredUser>, DbError> {
        let sql = format!("SELECT {USER_COLUMNS} FROM users WHERE lower(username) = lower($1)");
        Ok(self.client().await?.query_opt(&sql, &[&username]).await?.as_ref().map(stored_user))
    }

    pub async fn user_by_id(&self, id: i64) -> Result<Option<StoredUser>, DbError> {
        let sql = format!("SELECT {USER_COLUMNS} FROM users WHERE id = $1");
        Ok(self.client().await?.query_opt(&sql, &[&id]).await?.as_ref().map(stored_user))
    }

    pub async fn list_users(&self) -> Result<Vec<AccountSummary>, DbError> {
        let sql = format!(
            "SELECT id, username, display_name, email, role, disabled, {} AS created, {} AS last_login,
                    (SELECT COUNT(*) FROM sessions s WHERE s.user_id = users.id AND s.expires_at > now()) AS active_sessions
             FROM users ORDER BY lower(username)",
            epoch("created_at"),
            epoch("last_login_at")
        );
        Ok(self
            .client()
            .await?
            .query(&sql, &[])
            .await?
            .iter()
            .map(|r| AccountSummary {
                id: r.get("id"),
                username: r.get("username"),
                display_name: r.get("display_name"),
                email: r.get("email"),
                role: role_of(r.get("role")),
                disabled: r.get("disabled"),
                created_at: r.get("created"),
                last_login_at: r.get("last_login"),
                active_sessions: r.get::<_, i64>("active_sessions") as u32,
            })
            .collect())
    }

    pub async fn update_user(
        &self,
        id: i64,
        display_name: String,
        email: String,
        role: Role,
        disabled: bool,
    ) -> Result<StoredUser, DbError> {
        let mut client = self.client().await?;
        let tx = client.transaction().await?;
        let user = Self::user_for_change(&tx, id, !role.is_admin() || disabled).await?;
        let display_name = if display_name.is_empty() { &user.info.username } else { &display_name };
        tx.execute(
            "UPDATE users SET display_name = $2, email = $3, role = $4, disabled = $5 WHERE id = $1",
            &[&id, display_name, &email, &role.as_str(), &disabled],
        )
        .await?;
        if disabled {
            tx.execute("DELETE FROM sessions WHERE user_id = $1", &[&id]).await?;
        }
        tx.commit().await?;
        Ok(user)
    }

    pub async fn set_password(&self, id: i64, password_hash: String) -> Result<(), DbError> {
        self.client().await?.execute("UPDATE users SET password_hash = $2 WHERE id = $1", &[&id, &password_hash]).await?;
        Ok(())
    }

    pub async fn set_language(&self, id: i64, language: Option<String>) -> Result<(), DbError> {
        self.client().await?.execute("UPDATE users SET language = $2 WHERE id = $1", &[&id, &language]).await?;
        Ok(())
    }

    pub async fn delete_user(&self, id: i64) -> Result<StoredUser, DbError> {
        let mut client = self.client().await?;
        let tx = client.transaction().await?;
        let user = Self::user_for_change(&tx, id, true).await?;
        tx.execute("DELETE FROM users WHERE id = $1", &[&id]).await?;
        tx.commit().await?;
        Ok(user)
    }

    pub async fn touch_login(&self, id: i64) -> Result<(), DbError> {
        self.client().await?.execute("UPDATE users SET last_login_at = now() WHERE id = $1", &[&id]).await?;
        Ok(())
    }

    // ---- sessions ----------------------------------------------------------

    pub async fn create_session(
        &self,
        token_hash: String,
        user_id: i64,
        ttl_secs: i64,
        client_address: String,
        user_agent: String,
    ) -> Result<(), DbError> {
        let client = self.client().await?;
        client.execute("DELETE FROM sessions WHERE expires_at < now()", &[]).await?;
        client
            .execute(
                "INSERT INTO sessions (token_hash, user_id, expires_at, client, user_agent)
                 VALUES ($1, $2, now() + make_interval(secs => $3::bigint), $4, $5)",
                &[&token_hash, &user_id, &ttl_secs, &client_address, &user_agent],
            )
            .await?;
        Ok(())
    }

    /// Sessions of an account that have not expired, newest activity first.
    /// `current` marks the session with this token hash.
    pub async fn list_sessions(&self, user_id: i64, current: Option<String>) -> Result<Vec<SessionInfo>, DbError> {
        let sql = format!(
            "SELECT id, client, user_agent, token_hash IS NOT DISTINCT FROM $2 AS current,
                    {} AS created, {} AS seen, {} AS expires
             FROM sessions WHERE user_id = $1 AND expires_at > now() ORDER BY last_seen_at DESC",
            epoch("created_at"),
            epoch("last_seen_at"),
            epoch("expires_at")
        );
        Ok(self
            .client()
            .await?
            .query(&sql, &[&user_id, &current])
            .await?
            .iter()
            .map(|r| SessionInfo {
                id: r.get("id"),
                created_at: r.get("created"),
                last_seen_at: r.get("seen"),
                expires_at: r.get("expires"),
                client: r.get("client"),
                user_agent: r.get("user_agent"),
                current: r.get("current"),
            })
            .collect())
    }

    /// Ends one session of an account. Returns whether it existed.
    pub async fn delete_session_of(&self, user_id: i64, id: i64) -> Result<bool, DbError> {
        Ok(self.client().await?.execute("DELETE FROM sessions WHERE user_id = $1 AND id = $2", &[&user_id, &id]).await? > 0)
    }

    pub async fn count_active_sessions(&self) -> Result<u32, DbError> {
        let count: i64 =
            self.client().await?.query_one("SELECT COUNT(*) FROM sessions WHERE expires_at > now()", &[]).await?.get(0);
        Ok(count as u32)
    }

    pub async fn delete_expired_sessions(&self) -> Result<u64, DbError> {
        Ok(self.client().await?.execute("DELETE FROM sessions WHERE expires_at < now()", &[]).await?)
    }

    /// User of a valid session.
    pub async fn session_user(&self, token_hash: String) -> Result<Option<UserInfo>, DbError> {
        let client = self.client().await?;
        let row = client
            .query_opt(
                "UPDATE sessions s SET last_seen_at = now() FROM users u
                 WHERE s.token_hash = $1 AND u.id = s.user_id AND s.expires_at > now() AND NOT u.disabled
                 RETURNING u.id, u.username, u.display_name, u.email, u.role, u.language",
                &[&token_hash],
            )
            .await?;
        Ok(row.as_ref().map(user_info))
    }

    /// Ends a session and returns the username it belonged to.
    pub async fn delete_session(&self, token_hash: String) -> Result<Option<String>, DbError> {
        let row = self
            .client()
            .await?
            .query_opt(
                "DELETE FROM sessions s USING users u WHERE s.token_hash = $1 AND u.id = s.user_id RETURNING u.username",
                &[&token_hash],
            )
            .await?;
        Ok(row.map(|r| r.get(0)))
    }

    /// Ends all sessions of an account except the given one; returns how many.
    pub async fn delete_sessions_of(&self, user_id: i64, except: Option<String>) -> Result<u64, DbError> {
        Ok(self
            .client()
            .await?
            .execute("DELETE FROM sessions WHERE user_id = $1 AND token_hash IS DISTINCT FROM $2", &[&user_id, &except])
            .await?)
    }

    // ---- API tokens --------------------------------------------------------

    pub async fn create_api_token(&self, user_id: i64, name: String, prefix: String, token_hash: String) -> Result<i64, DbError> {
        Ok(self
            .client()
            .await?
            .query_one(
                "INSERT INTO api_tokens (user_id, name, prefix, token_hash) VALUES ($1, $2, $3, $4) RETURNING id",
                &[&user_id, &name, &prefix, &token_hash],
            )
            .await?
            .get(0))
    }

    pub async fn api_token_user(&self, token_hash: String) -> Result<Option<UserInfo>, DbError> {
        let row = self
            .client()
            .await?
            .query_opt(
                "UPDATE api_tokens t SET last_used_at = now() FROM users u
                 WHERE t.token_hash = $1 AND u.id = t.user_id AND NOT u.disabled
                 RETURNING u.id, u.username, u.display_name, u.email, u.role, u.language",
                &[&token_hash],
            )
            .await?;
        Ok(row.as_ref().map(user_info))
    }

    pub async fn list_api_tokens(&self, user_id: i64) -> Result<Vec<ApiTokenSummary>, DbError> {
        let sql = format!(
            "SELECT id, name, prefix, {} AS created, {} AS last_used FROM api_tokens WHERE user_id = $1 ORDER BY created_at DESC",
            epoch("created_at"),
            epoch("last_used_at")
        );
        Ok(self
            .client()
            .await?
            .query(&sql, &[&user_id])
            .await?
            .iter()
            .map(|r| ApiTokenSummary {
                id: r.get("id"),
                name: r.get("name"),
                prefix: r.get("prefix"),
                created_at: r.get("created"),
                last_used_at: r.get("last_used"),
            })
            .collect())
    }

    /// Deletes a token of an account and returns its name.
    pub async fn delete_api_token(&self, user_id: i64, id: i64) -> Result<Option<String>, DbError> {
        let row = self
            .client()
            .await?
            .query_opt("DELETE FROM api_tokens WHERE id = $1 AND user_id = $2 RETURNING name", &[&id, &user_id])
            .await?;
        Ok(row.map(|r| r.get(0)))
    }

    // ---- access log --------------------------------------------------------

    pub async fn log_access(
        &self,
        event: AccessEvent,
        username: &str,
        actor: Option<&str>,
        client: &str,
        detail: &str,
    ) -> Result<(), DbError> {
        self.client()
            .await?
            .execute(
                "INSERT INTO access_log (event, username, actor, client, detail) VALUES ($1, $2, $3, $4, $5)",
                &[&event.as_str(), &username, &actor, &client, &detail],
            )
            .await?;
        Ok(())
    }

    /// Log entries, newest first. `from` and `until` are Unix seconds
    /// (`until` exclusive). Unknown event names in old rows are skipped.
    pub async fn access_log(
        &self,
        from: Option<i64>,
        until: Option<i64>,
        username: Option<String>,
        event: Option<AccessEvent>,
        before_id: Option<i64>,
        limit: i64,
    ) -> Result<Vec<AccessLogEntry>, DbError> {
        let event = event.map(AccessEvent::as_str);
        let sql = format!(
            "SELECT id, {} AS at, event, username, actor, client, detail FROM access_log
             WHERE ($1::bigint IS NULL OR at >= to_timestamp($1::bigint))
               AND ($2::bigint IS NULL OR at < to_timestamp($2::bigint))
               AND ($3::text IS NULL OR lower(username) = lower($3) OR lower(actor) = lower($3))
               AND ($4::text IS NULL OR event = $4)
               AND ($5::bigint IS NULL OR id < $5)
             ORDER BY id DESC LIMIT $6",
            epoch("at")
        );
        let rows = self.client().await?.query(&sql, &[&from, &until, &username, &event, &before_id, &limit]).await?;
        Ok(rows
            .iter()
            .filter_map(|r| {
                Some(AccessLogEntry {
                    id: r.get("id"),
                    at: r.get("at"),
                    event: AccessEvent::parse(r.get("event"))?,
                    username: r.get("username"),
                    actor: r.get("actor"),
                    client: r.get("client"),
                    detail: r.get("detail"),
                })
            })
            .collect())
    }

    pub async fn count_access_log(&self) -> Result<i64, DbError> {
        Ok(self.client().await?.query_one("SELECT COUNT(*) FROM access_log", &[]).await?.get(0))
    }

    /// Deletes log entries older than the given number of days.
    pub async fn prune_access_log(&self, days: u32) -> Result<u64, DbError> {
        let days = i32::try_from(days).unwrap_or(i32::MAX);
        Ok(self.client().await?.execute("DELETE FROM access_log WHERE at < now() - make_interval(days => $1)", &[&days]).await?)
    }

    // ---- settings ----------------------------------------------------------

    pub async fn setting(&self, key: &str) -> Result<Option<String>, DbError> {
        Ok(self.client().await?.query_opt("SELECT value FROM settings WHERE key = $1", &[&key]).await?.map(|r| r.get(0)))
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<(), DbError> {
        self.client()
            .await?
            .execute(
                "INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
                &[&key, &value],
            )
            .await?;
        Ok(())
    }

    // ---- system ------------------------------------------------------------

    /// Applied schema version and PostgreSQL server version.
    pub async fn versions(&self) -> Result<(i32, String), DbError> {
        let client = self.client().await?;
        let schema: i32 = client.query_one("SELECT COALESCE(MAX(version), 0) FROM schema_migrations", &[]).await?.get(0);
        let server: String = client.query_one("SHOW server_version", &[]).await?.get(0);
        Ok((schema, server))
    }

    /// Size of the database in bytes; `None` without the right to read it.
    pub async fn database_size(&self) -> Option<i64> {
        let client = self.client().await.ok()?;
        client.query_one("SELECT pg_database_size(current_database())", &[]).await.ok().map(|r| r.get(0))
    }

    // ---- drafts ------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub async fn save_draft(
        &self,
        id: Option<i64>,
        user_id: i64,
        operation: &Operation,
        source: ChangeSource,
        status: DraftStatus,
        reason: Option<String>,
        conflicts: &[FieldConflict],
    ) -> Result<i64, DbError> {
        let op_json = serde_json::to_value(operation).map_err(|e| DbError::Other(e.to_string()))?;
        let conflicts_json = serde_json::to_value(conflicts).map_err(|e| DbError::Other(e.to_string()))?;
        let status = status_text(status);
        let client = self.client().await?;
        match id {
            Some(id) => {
                client
                    .execute(
                        "UPDATE drafts SET operation = $2, status = $3, reason = $4, conflicts = $5, updated_at = now() WHERE id = $1",
                        &[&id, &op_json, &status, &reason, &conflicts_json],
                    )
                    .await?;
                Ok(id)
            }
            None => Ok(client
                .query_one(
                    "INSERT INTO drafts (user_id, project, target, description, operation, source, status, reason, conflicts)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
                    &[
                        &user_id,
                        &operation.project(),
                        &operation.target(),
                        &operation.describe(),
                        &op_json,
                        &source.as_str(),
                        &status,
                        &reason,
                        &conflicts_json,
                    ],
                )
                .await?
                .get(0)),
        }
    }

    pub async fn delete_draft(&self, id: i64) -> Result<(), DbError> {
        self.client().await?.execute("DELETE FROM drafts WHERE id = $1", &[&id]).await?;
        Ok(())
    }

    /// Drafts, optionally limited to a project, a status or one id.
    pub async fn drafts(&self, project: Option<String>, status: Option<DraftStatus>) -> Result<Vec<Draft>, DbError> {
        self.query_drafts(project, status, None).await
    }

    async fn query_drafts(
        &self,
        project: Option<String>,
        status: Option<DraftStatus>,
        id: Option<i64>,
    ) -> Result<Vec<Draft>, DbError> {
        let status = status.map(status_text);
        let sql = format!(
            "SELECT d.id, d.user_id, u.username, d.project, d.target, d.description, d.operation, d.source, d.status, d.reason,
                    d.conflicts, {} AS created, {} AS updated
             FROM drafts d JOIN users u ON u.id = d.user_id
             WHERE ($1::text IS NULL OR d.project = $1) AND ($2::text IS NULL OR d.status = $2) AND ($3::bigint IS NULL OR d.id = $3)
             ORDER BY d.id",
            epoch("d.created_at"),
            epoch("d.updated_at")
        );
        let rows = self.client().await?.query(&sql, &[&project, &status, &id]).await?;
        let mut out = Vec::new();
        for row in rows {
            let id: i64 = row.get("id");
            let op_json: serde_json::Value = row.get("operation");
            let Ok(operation) = serde_json::from_value::<Operation>(op_json) else {
                tracing::warn!(draft = id, "Entwurf mit unlesbarer Operation übersprungen");
                continue;
            };
            let conflicts_json: serde_json::Value = row.get("conflicts");
            let conflicts: Vec<FieldConflict> = serde_json::from_value(conflicts_json).unwrap_or_default();
            let status: &str = row.get("status");
            let source: &str = row.get("source");
            out.push(Draft {
                summary: DraftSummary {
                    id,
                    project: row.get("project"),
                    target: row.get("target"),
                    description: row.get("description"),
                    status: if status == "conflict" { DraftStatus::Conflict } else { DraftStatus::Pending },
                    reason: row.get("reason"),
                    conflicts,
                    username: row.get("username"),
                    created_at: row.get("created"),
                    updated_at: row.get("updated"),
                },
                user_id: row.get("user_id"),
                operation,
                source: ChangeSource::parse(source).unwrap_or(ChangeSource::Web),
            });
        }
        Ok(out)
    }

    pub async fn draft(&self, id: i64) -> Result<Option<Draft>, DbError> {
        Ok(self.query_drafts(None, None, Some(id)).await?.into_iter().next())
    }

    pub async fn count_pending_drafts(&self) -> Result<u32, DbError> {
        let count: i64 =
            self.client().await?.query_one("SELECT COUNT(*) FROM drafts WHERE status = 'pending'", &[]).await?.get(0);
        Ok(count as u32)
    }
}

/// Helpers for tests against a real PostgreSQL. Set
/// `SCOPEBOARD_TEST_DATABASE_URL`; every call gets a fresh schema.
pub mod testing {
    use super::*;

    pub fn test_database_url() -> Option<String> {
        std::env::var("SCOPEBOARD_TEST_DATABASE_URL").ok().filter(|v| !v.trim().is_empty())
    }

    /// Creates an empty schema and returns its name.
    pub async fn fresh_schema(url: &str) -> String {
        let (client, connection) = tokio_postgres::connect(url, NoTls).await.expect("test database");
        tokio::spawn(connection);
        let schema = format!(
            "t_{}",
            crate::auth::new_token("").to_ascii_lowercase().replace(['-', '_'], "").chars().take(20).collect::<String>()
        );
        client.batch_execute(&format!("CREATE SCHEMA {schema}")).await.expect("create schema");
        schema
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_db() -> Option<Db> {
        let url = testing::test_database_url()?;
        let schema = testing::fresh_schema(&url).await;
        let db = Db::connect(&url, Some(&schema)).unwrap();
        db.migrate().await.unwrap();
        // Migrations are idempotent.
        db.migrate().await.unwrap();
        Some(db)
    }

    #[tokio::test]
    async fn users_sessions_tokens_drafts() {
        let Some(db) = test_db().await else {
            eprintln!("SCOPEBOARD_TEST_DATABASE_URL nicht gesetzt, Test übersprungen");
            return;
        };
        let id = db.create_user("Anna".into(), "Anna A.".into(), "anna@x".into(), "hash".into(), Role::Admin).await.unwrap();
        assert_eq!(db.count_users().await.unwrap(), 1);
        // Usernames are case-insensitive.
        assert!(db.user_by_name("anna".into()).await.unwrap().is_some());
        let duplicate = db.create_user("ANNA".into(), "x".into(), "x".into(), "h".into(), Role::Viewer).await;
        assert!(duplicate.unwrap_err().is_unique_violation());

        db.create_session("s1".into(), id, 3600, "10.0.0.1".into(), "Firefox".into()).await.unwrap();
        assert_eq!(db.session_user("s1".into()).await.unwrap().unwrap().username, "Anna");
        db.create_session("s0".into(), id, -1, String::new(), String::new()).await.unwrap();
        assert!(db.session_user("s0".into()).await.unwrap().is_none());
        db.create_session("s2".into(), id, 3600, "10.0.0.2".into(), String::new()).await.unwrap();
        let sessions = db.list_sessions(id, Some("s1".into())).await.unwrap();
        assert_eq!(sessions.len(), 2, "expired sessions are not listed");
        let own = sessions.iter().find(|s| s.current).unwrap();
        assert_eq!((own.client.as_str(), own.user_agent.as_str()), ("10.0.0.1", "Firefox"));
        assert_eq!(db.list_users().await.unwrap()[0].active_sessions, 2);
        let other = sessions.iter().find(|s| !s.current).unwrap().id;
        assert!(db.delete_session_of(id, other).await.unwrap());
        assert!(!db.delete_session_of(id + 1, own.id).await.unwrap(), "only sessions of the given account");
        assert_eq!(db.count_active_sessions().await.unwrap(), 1);
        db.create_session("s3".into(), id, 3600, String::new(), String::new()).await.unwrap();
        assert_eq!(db.delete_sessions_of(id, Some("s1".into())).await.unwrap(), 1);
        assert_eq!(db.delete_session("s1".into()).await.unwrap().as_deref(), Some("Anna"));
        db.create_session("s1".into(), id, 3600, String::new(), String::new()).await.unwrap();

        db.create_api_token(id, "cli".into(), "sbt_abcd".into(), "t1".into()).await.unwrap();
        assert!(db.api_token_user("t1".into()).await.unwrap().is_some());
        let tokens = db.list_api_tokens(id).await.unwrap();
        assert_eq!(tokens.len(), 1);
        assert!(tokens[0].last_used_at.is_some());
        db.create_api_token(id, "alt".into(), "sbt_efgh".into(), "t2".into()).await.unwrap();
        let old = db.list_api_tokens(id).await.unwrap().into_iter().find(|t| t.name == "alt").unwrap().id;
        assert_eq!(db.delete_api_token(id, old).await.unwrap().as_deref(), Some("alt"));
        assert_eq!(db.delete_api_token(id, old).await.unwrap(), None);

        db.create_user("Zoe".into(), "Zoe".into(), String::new(), "hash".into(), Role::Admin).await.unwrap();
        db.update_user(id, "Anna".into(), "anna@x".into(), Role::Admin, true).await.unwrap();
        assert!(db.session_user("s1".into()).await.unwrap().is_none());
        assert!(db.api_token_user("t1".into()).await.unwrap().is_none());
        let users = db.list_users().await.unwrap();
        assert!(users[0].disabled);
        assert!(users[0].created_at > 0);

        let op = Operation::DeleteCard { project: "x".into(), card: "X-1".into(), base_version: "v".into() };
        let draft =
            db.save_draft(None, id, &op, ChangeSource::Web, DraftStatus::Pending, Some("offline".into()), &[]).await.unwrap();
        assert_eq!(db.count_pending_drafts().await.unwrap(), 1);
        let drafts = db.drafts(Some("x".into()), None).await.unwrap();
        assert_eq!(drafts[0].operation, op);
        assert_eq!(drafts[0].summary.description, "Karte X-1 löschen");
        let conflict = FieldConflict {
            field: "status".into(),
            label: "Status".into(),
            base: None,
            ours: Some("a".into()),
            theirs: Some("b".into()),
        };
        db.save_draft(Some(draft), id, &op, ChangeSource::Web, DraftStatus::Conflict, None, std::slice::from_ref(&conflict))
            .await
            .unwrap();
        assert_eq!(db.count_pending_drafts().await.unwrap(), 0);
        assert_eq!(db.draft(draft).await.unwrap().unwrap().summary.conflicts, vec![conflict]);
        db.delete_draft(draft).await.unwrap();
        assert!(db.draft(draft).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn concurrent_admin_changes_preserve_an_active_admin() {
        let Some(db) = test_db().await else { return };
        let anna = db.create_user("Anna".into(), "Anna".into(), String::new(), "hash".into(), Role::Admin).await.unwrap();
        let zoe = db.create_user("Zoe".into(), "Zoe".into(), String::new(), "hash".into(), Role::Admin).await.unwrap();

        let (disable, delete) =
            tokio::join!(db.update_user(anna, "Anna".into(), String::new(), Role::Admin, true), db.delete_user(zoe));

        assert!(matches!((disable, delete), (Ok(_), Err(DbError::LastActiveAdmin)) | (Err(DbError::LastActiveAdmin), Ok(_))));
        let active_admins = db.list_users().await.unwrap().into_iter().filter(|user| user.role.is_admin() && !user.disabled);
        assert_eq!(active_admins.count(), 1);
    }

    #[tokio::test]
    async fn access_log_and_settings() {
        let Some(db) = test_db().await else {
            eprintln!("SCOPEBOARD_TEST_DATABASE_URL nicht gesetzt, Test übersprungen");
            return;
        };
        db.log_access(AccessEvent::LoginFailed, "Mallory", None, "10.0.0.9", "unknown_account").await.unwrap();
        db.log_access(AccessEvent::Login, "anna", None, "10.0.0.1", "").await.unwrap();
        db.log_access(AccessEvent::RoleChanged, "bert", Some("Anna"), "10.0.0.1", "editor → admin").await.unwrap();
        assert_eq!(db.count_access_log().await.unwrap(), 3);

        let all = db.access_log(None, None, None, None, None, 10).await.unwrap();
        assert_eq!(
            all.iter().map(|e| e.event).collect::<Vec<_>>(),
            vec![AccessEvent::RoleChanged, AccessEvent::Login, AccessEvent::LoginFailed]
        );
        // The account filter matches the account concerned and the actor, case-insensitively.
        let anna = db.access_log(None, None, Some("ANNA".into()), None, None, 10).await.unwrap();
        assert_eq!(anna.len(), 2);
        let failed = db.access_log(None, None, None, Some(AccessEvent::LoginFailed), None, 10).await.unwrap();
        assert_eq!(failed[0].username, "Mallory");
        assert_eq!(failed[0].detail, "unknown_account");
        // Paging and time range.
        let older = db.access_log(None, None, None, None, Some(all[0].id), 1).await.unwrap();
        assert_eq!(older[0].event, AccessEvent::Login);
        let now = now();
        assert_eq!(db.access_log(Some(now - 60), Some(now + 60), None, None, None, 10).await.unwrap().len(), 3);
        assert!(db.access_log(Some(now + 3600), None, None, None, None, 10).await.unwrap().is_empty());

        assert_eq!(db.prune_access_log(1).await.unwrap(), 0, "fresh entries stay");
        assert_eq!(db.prune_access_log(0).await.unwrap(), 3);

        assert_eq!(db.setting("x").await.unwrap(), None);
        db.set_setting("x", "1").await.unwrap();
        db.set_setting("x", "2").await.unwrap();
        assert_eq!(db.setting("x").await.unwrap().as_deref(), Some("2"));

        let (schema, server) = db.versions().await.unwrap();
        assert_eq!(schema, SCHEMA_VERSION);
        assert!(!server.is_empty());
    }
}
