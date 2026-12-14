//! PostgreSQL database for accounts, sessions, API tokens and drafts.
//!
//! Plans never live here: the database only holds application state that
//! does not belong into the planning repository.

use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod};
use scopeboard_core::model::{
    AccountSummary, ApiTokenSummary, ChangeSource, DraftStatus, DraftSummary, FieldConflict, Role, UserInfo,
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
];

/// Arbitrary but fixed key for the migration advisory lock.
const MIGRATION_LOCK: i64 = 0x5c09_eb0a_7d00_0001;
const SETUP_LOCK: i64 = 0x5c09_eb0a_7d00_0002;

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

    pub async fn count_active_admins(&self) -> Result<i64, DbError> {
        Ok(self.client().await?.query_one("SELECT COUNT(*) FROM users WHERE role = 'admin' AND NOT disabled", &[]).await?.get(0))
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
            "SELECT id, username, display_name, email, role, disabled, {} AS created, {} AS last_login FROM users ORDER BY lower(username)",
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
    ) -> Result<(), DbError> {
        let mut client = self.client().await?;
        let tx = client.transaction().await?;
        tx.execute(
            "UPDATE users SET display_name = $2, email = $3, role = $4, disabled = $5 WHERE id = $1",
            &[&id, &display_name, &email, &role.as_str(), &disabled],
        )
        .await?;
        if disabled {
            tx.execute("DELETE FROM sessions WHERE user_id = $1", &[&id]).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_password(&self, id: i64, password_hash: String) -> Result<(), DbError> {
        self.client().await?.execute("UPDATE users SET password_hash = $2 WHERE id = $1", &[&id, &password_hash]).await?;
        Ok(())
    }

    pub async fn set_language(&self, id: i64, language: Option<String>) -> Result<(), DbError> {
        self.client().await?.execute("UPDATE users SET language = $2 WHERE id = $1", &[&id, &language]).await?;
        Ok(())
    }

    pub async fn delete_user(&self, id: i64) -> Result<(), DbError> {
        self.client().await?.execute("DELETE FROM users WHERE id = $1", &[&id]).await?;
        Ok(())
    }

    pub async fn touch_login(&self, id: i64) -> Result<(), DbError> {
        self.client().await?.execute("UPDATE users SET last_login_at = now() WHERE id = $1", &[&id]).await?;
        Ok(())
    }

    // ---- sessions ----------------------------------------------------------

    pub async fn create_session(&self, token_hash: String, user_id: i64, ttl_secs: i64) -> Result<(), DbError> {
        let client = self.client().await?;
        client.execute("DELETE FROM sessions WHERE expires_at < now()", &[]).await?;
        client
            .execute(
                "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, now() + make_interval(secs => $3::bigint))",
                &[&token_hash, &user_id, &ttl_secs],
            )
            .await?;
        Ok(())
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

    pub async fn delete_session(&self, token_hash: String) -> Result<(), DbError> {
        self.client().await?.execute("DELETE FROM sessions WHERE token_hash = $1", &[&token_hash]).await?;
        Ok(())
    }

    pub async fn delete_sessions_of(&self, user_id: i64, except: Option<String>) -> Result<(), DbError> {
        self.client()
            .await?
            .execute("DELETE FROM sessions WHERE user_id = $1 AND token_hash IS DISTINCT FROM $2", &[&user_id, &except])
            .await?;
        Ok(())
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

    pub async fn delete_api_token(&self, user_id: i64, id: i64) -> Result<bool, DbError> {
        Ok(self.client().await?.execute("DELETE FROM api_tokens WHERE id = $1 AND user_id = $2", &[&id, &user_id]).await? > 0)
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
        assert_eq!(db.count_active_admins().await.unwrap(), 1);
        // Usernames are case-insensitive.
        assert!(db.user_by_name("anna".into()).await.unwrap().is_some());
        let duplicate = db.create_user("ANNA".into(), "x".into(), "x".into(), "h".into(), Role::Viewer).await;
        assert!(duplicate.unwrap_err().is_unique_violation());

        db.create_session("s1".into(), id, 3600).await.unwrap();
        assert_eq!(db.session_user("s1".into()).await.unwrap().unwrap().username, "Anna");
        db.create_session("s0".into(), id, -1).await.unwrap();
        assert!(db.session_user("s0".into()).await.unwrap().is_none());

        db.create_api_token(id, "cli".into(), "sbt_abcd".into(), "t1".into()).await.unwrap();
        assert!(db.api_token_user("t1".into()).await.unwrap().is_some());
        let tokens = db.list_api_tokens(id).await.unwrap();
        assert_eq!(tokens.len(), 1);
        assert!(tokens[0].last_used_at.is_some());

        db.update_user(id, "Anna".into(), "anna@x".into(), Role::Admin, true).await.unwrap();
        assert!(db.session_user("s1".into()).await.unwrap().is_none());
        assert!(db.api_token_user("t1".into()).await.unwrap().is_none());
        assert_eq!(db.count_active_admins().await.unwrap(), 0);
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
}
