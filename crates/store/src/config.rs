//! Configuration from environment variables. Empty values count as unset.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitMode {
    /// The planning repository lives only in the data volume.
    Local,
    /// The planning repository is a clone of an existing HTTPS remote.
    Remote { url: String, username: Option<String>, token: Option<String> },
}

impl GitMode {
    pub fn name(&self) -> &'static str {
        match self {
            GitMode::Local => "local",
            GitMode::Remote { .. } => "remote",
        }
    }

    pub fn is_remote(&self) -> bool {
        matches!(self, GitMode::Remote { .. })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Config {
    pub listen: SocketAddr,
    pub public_url: Option<String>,
    pub data_dir: PathBuf,
    pub database_url: String,
    /// Optional schema (search_path), for example for tests.
    pub database_schema: Option<String>,
    pub cookie_secure: bool,
    pub session_ttl: Duration,
    pub trust_proxy_headers: bool,
    pub git_mode: GitMode,
    pub branch: String,
    pub fetch_interval: Duration,
    pub committer_name: String,
    pub committer_email: String,
    pub webhook_secret: Option<String>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Secrets are never printed.
        let remote = match &self.git_mode {
            GitMode::Local => "local".to_string(),
            GitMode::Remote { url, username, token } => format!(
                "remote url={} user={} token={}",
                redact_url(url),
                username.as_deref().unwrap_or("-"),
                if token.is_some() { "set" } else { "unset" }
            ),
        };
        f.debug_struct("Config")
            .field("listen", &self.listen)
            .field("public_url", &self.public_url)
            .field("data_dir", &self.data_dir)
            .field("database", &redact_url(&self.database_url))
            .field("database_schema", &self.database_schema)
            .field("cookie_secure", &self.cookie_secure)
            .field("session_ttl", &self.session_ttl)
            .field("trust_proxy_headers", &self.trust_proxy_headers)
            .field("git", &remote)
            .field("branch", &self.branch)
            .field("fetch_interval", &self.fetch_interval)
            .field("committer", &format!("{} <{}>", self.committer_name, self.committer_email))
            .field("webhook_secret", &self.webhook_secret.as_ref().map(|_| "set"))
            .finish()
    }
}

/// Removes user information from a URL for display and logs.
pub fn redact_url(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
            let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
            if path.is_empty() { format!("{scheme}://{host}") } else { format!("{scheme}://{host}/{path}") }
        }
        None => url.to_string(),
    }
}

fn is_valid_branch(branch: &str) -> bool {
    !branch.is_empty()
        && branch.len() <= 100
        && !branch.starts_with(['-', '/', '.'])
        && !branch.ends_with(['/', '.'])
        && !branch.contains("..")
        && !branch.contains("//")
        && !branch.ends_with(".lock")
        && branch.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '.'))
}

fn is_valid_email(email: &str) -> bool {
    !email.is_empty() && !email.contains(['<', '>', '\n']) && email.contains('@')
}

impl Config {
    /// Reads the configuration through `get`, normally `std::env::var`.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let var = |name: &str| get(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let flag = |name: &str, default: bool| -> Result<bool, String> {
            match var(name).as_deref().map(str::to_ascii_lowercase).as_deref() {
                None => Ok(default),
                Some("1" | "true" | "yes" | "on") => Ok(true),
                Some("0" | "false" | "no" | "off") => Ok(false),
                Some(other) => Err(format!("{name}: `{other}` ist kein Wahrheitswert (true/false).")),
            }
        };
        let number = |name: &str, default: u64, min: u64, max: u64| -> Result<u64, String> {
            match var(name) {
                None => Ok(default),
                Some(v) => match v.parse::<u64>() {
                    Ok(n) if (min..=max).contains(&n) => Ok(n),
                    _ => Err(format!("{name}: `{v}` muss eine Zahl zwischen {min} und {max} sein.")),
                },
            }
        };

        let listen = var("SCOPEBOARD_LISTEN").unwrap_or_else(|| "0.0.0.0:8080".into());
        let listen: SocketAddr =
            listen.parse().map_err(|_| format!("SCOPEBOARD_LISTEN: `{listen}` ist keine Adresse wie 0.0.0.0:8080."))?;
        let public_url = var("SCOPEBOARD_PUBLIC_URL").map(|u| u.trim_end_matches('/').to_string());
        if let Some(url) = &public_url
            && !(url.starts_with("http://") || url.starts_with("https://"))
        {
            return Err("SCOPEBOARD_PUBLIC_URL muss mit http:// oder https:// beginnen.".into());
        }
        let data_dir = PathBuf::from(var("SCOPEBOARD_DATA_DIR").unwrap_or_else(|| "/data".into()));
        let database_url = var("SCOPEBOARD_DATABASE_URL")
            .ok_or("SCOPEBOARD_DATABASE_URL fehlt, z. B. postgres://scopeboard:<passwort>@db:5432/scopeboard.")?;
        if !(database_url.starts_with("postgres://") || database_url.starts_with("postgresql://")) {
            return Err("SCOPEBOARD_DATABASE_URL muss mit postgres:// beginnen.".into());
        }
        let database_schema = var("SCOPEBOARD_DATABASE_SCHEMA");
        if database_schema
            .as_deref()
            .is_some_and(|s| !s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))
        {
            return Err("SCOPEBOARD_DATABASE_SCHEMA darf nur Kleinbuchstaben, Ziffern und _ enthalten.".into());
        }
        let cookie_secure = flag("SCOPEBOARD_COOKIE_SECURE", public_url.as_deref().is_some_and(|u| u.starts_with("https://")))?;
        let session_ttl = Duration::from_secs(number("SCOPEBOARD_SESSION_TTL_HOURS", 12, 1, 24 * 90)? * 3600);
        let trust_proxy_headers = flag("SCOPEBOARD_TRUST_PROXY_HEADERS", false)?;

        let git_mode = match var("SCOPEBOARD_GIT_MODE").as_deref().unwrap_or("local") {
            "local" => GitMode::Local,
            "remote" => {
                let url =
                    var("SCOPEBOARD_GIT_REMOTE_URL").ok_or("SCOPEBOARD_GIT_REMOTE_URL fehlt für SCOPEBOARD_GIT_MODE=remote.")?;
                if !url.starts_with("https://") && !url.starts_with("http://") {
                    return Err("SCOPEBOARD_GIT_REMOTE_URL muss eine HTTP(S)-URL sein.".into());
                }
                if url.split_once("://").is_some_and(|(_, rest)| rest.split('/').next().unwrap_or("").contains('@')) {
                    return Err(
                        "SCOPEBOARD_GIT_REMOTE_URL darf keine Zugangsdaten enthalten. Dafür SCOPEBOARD_GIT_USERNAME und SCOPEBOARD_GIT_TOKEN verwenden."
                            .into(),
                    );
                }
                GitMode::Remote { url, username: var("SCOPEBOARD_GIT_USERNAME"), token: var("SCOPEBOARD_GIT_TOKEN") }
            }
            other => return Err(format!("SCOPEBOARD_GIT_MODE: `{other}` ist weder local noch remote.")),
        };
        let branch = var("SCOPEBOARD_GIT_BRANCH").unwrap_or_else(|| "main".into());
        if !is_valid_branch(&branch) {
            return Err(format!("SCOPEBOARD_GIT_BRANCH: `{branch}` ist kein gültiger Branch-Name."));
        }
        let fetch_interval = Duration::from_secs(number("SCOPEBOARD_GIT_FETCH_INTERVAL_SECS", 60, 5, 86_400)?);
        let committer_name = var("SCOPEBOARD_GIT_COMMITTER_NAME").unwrap_or_else(|| "Scopeboard".into());
        let committer_email = var("SCOPEBOARD_GIT_COMMITTER_EMAIL").unwrap_or_else(|| "scopeboard@localhost".into());
        if committer_name.contains(['<', '>', '\n']) || !is_valid_email(&committer_email) {
            return Err("SCOPEBOARD_GIT_COMMITTER_NAME/EMAIL sind ungültig.".into());
        }
        let webhook_secret = var("SCOPEBOARD_WEBHOOK_SECRET");
        if webhook_secret.as_deref().is_some_and(|s| s.len() < 16) {
            return Err("SCOPEBOARD_WEBHOOK_SECRET muss mindestens 16 Zeichen lang sein.".into());
        }
        Ok(Config {
            listen,
            public_url,
            data_dir,
            database_url,
            database_schema,
            cookie_secure,
            session_ttl,
            trust_proxy_headers,
            git_mode,
            branch,
            fetch_interval,
            committer_name,
            committer_email,
            webhook_secret,
        })
    }

    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    pub fn repo_dir(&self) -> PathBuf {
        self.data_dir.join("repo")
    }

    /// Home directory for Git; the container root file system is read-only.
    pub fn git_home(&self) -> PathBuf {
        self.data_dir.join("home")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn config(vars: &[(&str, &str)]) -> Result<Config, String> {
        let mut map: HashMap<String, String> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        map.entry("SCOPEBOARD_DATABASE_URL".into()).or_insert_with(|| "postgres://sb:geheim@db:5432/sb".into());
        Config::from_lookup(|name| map.get(name).cloned())
    }

    #[test]
    fn defaults() {
        let c = config(&[]).unwrap();
        assert_eq!(c.git_mode, GitMode::Local);
        assert_eq!(c.branch, "main");
        assert_eq!(c.listen.port(), 8080);
        assert!(!c.cookie_secure);
    }

    #[test]
    fn empty_values_are_unset() {
        let c = config(&[("SCOPEBOARD_PUBLIC_URL", ""), ("SCOPEBOARD_GIT_MODE", " ")]).unwrap();
        assert_eq!(c.public_url, None);
        assert_eq!(c.git_mode, GitMode::Local);
    }

    #[test]
    fn remote_mode() {
        let c = config(&[
            ("SCOPEBOARD_GIT_MODE", "remote"),
            ("SCOPEBOARD_GIT_REMOTE_URL", "https://git.example.org/plans/all.git"),
            ("SCOPEBOARD_GIT_TOKEN", "secret-token"),
            ("SCOPEBOARD_PUBLIC_URL", "https://board.example.org/"),
        ])
        .unwrap();
        assert!(c.git_mode.is_remote());
        assert!(c.cookie_secure);
        assert_eq!(c.public_url.as_deref(), Some("https://board.example.org"));
        let debug = format!("{c:?}");
        assert!(!debug.contains("secret-token"));
        assert!(!debug.contains("geheim"));
    }

    #[test]
    fn rejects_bad_values() {
        assert!(config(&[("SCOPEBOARD_GIT_MODE", "remote")]).is_err());
        assert!(
            config(&[("SCOPEBOARD_GIT_MODE", "remote"), ("SCOPEBOARD_GIT_REMOTE_URL", "https://user:pw@git.example.org/a.git")])
                .is_err()
        );
        assert!(config(&[("SCOPEBOARD_GIT_BRANCH", "../x")]).is_err());
        assert!(config(&[("SCOPEBOARD_COOKIE_SECURE", "vielleicht")]).is_err());
        assert!(config(&[("SCOPEBOARD_WEBHOOK_SECRET", "short")]).is_err());
        assert!(config(&[("SCOPEBOARD_GIT_FETCH_INTERVAL_SECS", "1")]).is_err());
        assert!(config(&[("SCOPEBOARD_DATABASE_URL", "mysql://x")]).is_err());
        assert!(config(&[("SCOPEBOARD_DATABASE_SCHEMA", "a;drop")]).is_err());
    }

    #[test]
    fn redacts_urls() {
        assert_eq!(redact_url("https://u:p@host/a.git"), "https://host/a.git");
        assert_eq!(redact_url("https://host"), "https://host");
    }
}
