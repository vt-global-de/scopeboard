//! Thin wrapper around the `git` command line.
//!
//! Credentials never appear in URLs, arguments or files: Git asks the
//! Scopeboard binary itself through `GIT_ASKPASS` (see [`askpass_reply`]),
//! which answers from the process environment.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use thiserror::Error;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// Marker variable that switches the binary into askpass mode.
pub const ASKPASS_MARKER: &str = "SCOPEBOARD_GIT_ASKPASS";

const LOCAL_TIMEOUT: Duration = Duration::from_secs(60);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum GitError {
    #[error("Git konnte nicht gestartet werden: {0}")]
    Spawn(String),
    #[error("Zeitüberschreitung bei `git {0}`.")]
    Timeout(String),
    /// The remote branch moved on; the push can be retried on a new base.
    #[error("Das Remote hat den Push abgelehnt, weil der Branch weitergelaufen ist.")]
    Rejected,
    /// The remote refused the push permanently (protection, hooks, rights).
    #[error("Das Remote verweigert den Push: {0}")]
    Refused(String),
    #[error("Die Anmeldung am Git-Remote ist fehlgeschlagen.")]
    Authentication,
    #[error("Das Git-Remote ist nicht erreichbar: {0}")]
    Unavailable(String),
    /// Switching from local to remote mode would discard local history.
    #[error(
        "Wechsel auf SCOPEBOARD_GIT_MODE=remote abgebrochen: Branch `{0}` im Remote enthält die lokale Historie nicht. Lokalen Stand zuerst in das Remote pushen oder ein leeres Remote verwenden."
    )]
    Diverged(String),
    #[error("`git {command}` ist fehlgeschlagen: {message}")]
    Failed { command: String, message: String },
}

impl GitError {
    /// Whether retrying later may succeed without changing anything.
    pub fn is_transient(&self) -> bool {
        matches!(self, GitError::Timeout(_) | GitError::Unavailable(_))
    }
}

/// Answers a Git credential prompt from the environment.
///
/// Git calls `$GIT_ASKPASS "Username for 'https://host': "` and
/// `$GIT_ASKPASS "Password for 'https://user@host': "`.
pub fn askpass_reply(prompt: &str, get: impl Fn(&str) -> Option<String>) -> String {
    let get = |name: &str| get(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if prompt.to_ascii_lowercase().starts_with("username") {
        get("SCOPEBOARD_GIT_USERNAME").unwrap_or_else(|| "oauth2".into())
    } else {
        get("SCOPEBOARD_GIT_TOKEN").unwrap_or_default()
    }
}

#[derive(Debug, Clone)]
pub struct Git {
    dir: PathBuf,
    home: PathBuf,
    askpass: Option<PathBuf>,
}

/// Output of a successful command.
#[derive(Debug, Clone)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
}

fn summarize(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("hint:")).collect();
    let text = lines.join(" ");
    let mut text = text.replace(['\r', '\n'], " ");
    if text.len() > 400 {
        let mut cut = 400;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push('…');
    }
    text
}

fn classify(command: &str, stderr: &str) -> GitError {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("authentication failed")
        || lower.contains("could not read username")
        || lower.contains("could not read password")
        || lower.contains("http basic: access denied")
        || lower.contains("the requested url returned error: 401")
        || lower.contains("the requested url returned error: 403")
    {
        return GitError::Authentication;
    }
    if lower.contains("could not resolve host")
        || lower.contains("failed to connect")
        || lower.contains("connection refused")
        || lower.contains("connection timed out")
        || lower.contains("operation timed out")
        || lower.contains("network is unreachable")
        || lower.contains("the remote end hung up unexpectedly")
        || lower.contains("returned error: 502")
        || lower.contains("returned error: 503")
        || lower.contains("returned error: 504")
        || lower.contains("ssl")
        || lower.contains("unable to access")
    {
        return GitError::Unavailable(summarize(stderr));
    }
    if command == "push" {
        if lower.contains("remote rejected") || lower.contains("pre-receive hook declined") || lower.contains("protected branch")
        {
            return GitError::Refused(summarize(stderr));
        }
        if lower.contains("[rejected]") || lower.contains("non-fast-forward") || lower.contains("fetch first") {
            return GitError::Rejected;
        }
    }
    GitError::Failed { command: command.to_string(), message: summarize(stderr) }
}

impl Git {
    pub fn new(dir: impl Into<PathBuf>, home: impl Into<PathBuf>, askpass: Option<PathBuf>) -> Self {
        Git { dir: dir.into(), home: home.into(), askpass }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn command(&self, cwd: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new("git");
        cmd.current_dir(cwd)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.autocrlf=false",
                "-c",
                "core.quotepath=off",
                "-c",
                "credential.helper=",
                "-c",
                "safe.directory=*",
                "-c",
                "init.defaultBranch=main",
                "-c",
                "advice.detachedHead=false",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "tag.gpgSign=false",
                "-c",
                "log.showSignature=false",
            ])
            .args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into()))
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(askpass) = &self.askpass {
            cmd.env("GIT_ASKPASS", askpass).env(ASKPASS_MARKER, "1");
            for name in ["SCOPEBOARD_GIT_USERNAME", "SCOPEBOARD_GIT_TOKEN"] {
                if let Some(value) = std::env::var_os(name) {
                    cmd.env(name, value);
                }
            }
        }
        cmd
    }

    async fn execute(&self, cwd: &Path, args: &[&str], input: Option<&[u8]>, timeout: Duration) -> Result<Output, GitError> {
        let name = args.first().copied().unwrap_or("git").to_string();
        let mut cmd = self.command(cwd, args);
        if input.is_some() {
            cmd.stdin(Stdio::piped());
        }
        let mut child = cmd.spawn().map_err(|e| GitError::Spawn(e.to_string()))?;
        if let Some(input) = input {
            let mut stdin = child.stdin.take().expect("stdin is piped");
            stdin.write_all(input).await.map_err(|e| GitError::Spawn(e.to_string()))?;
            drop(stdin);
        }
        let output = tokio::time::timeout(timeout, child.wait_with_output())
            .await
            .map_err(|_| GitError::Timeout(name.clone()))?
            .map_err(|e| GitError::Spawn(e.to_string()))?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if output.status.success() { Ok(Output { stdout, stderr }) } else { Err(classify(&name, &stderr)) }
    }

    /// Runs a local command in the repository.
    pub async fn run(&self, args: &[&str]) -> Result<Output, GitError> {
        self.execute(&self.dir, args, None, LOCAL_TIMEOUT).await
    }

    /// Runs a local command and returns only stdout.
    pub async fn text(&self, args: &[&str]) -> Result<String, GitError> {
        Ok(self.run(args).await?.stdout)
    }

    /// Runs a command that talks to the remote.
    pub async fn network(&self, args: &[&str]) -> Result<Output, GitError> {
        self.execute(&self.dir, args, None, NETWORK_TIMEOUT).await
    }

    /// Runs a network command in another directory, for example `clone`.
    pub async fn network_in(&self, cwd: &Path, args: &[&str]) -> Result<Output, GitError> {
        self.execute(cwd, args, None, NETWORK_TIMEOUT).await
    }

    /// Runs a command with input on stdin.
    pub async fn run_with_input(&self, args: &[&str], input: &[u8]) -> Result<Output, GitError> {
        self.execute(&self.dir, args, Some(input), LOCAL_TIMEOUT).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_errors() {
        assert_eq!(
            classify("push", " ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs"),
            GitError::Rejected
        );
        assert!(matches!(
            classify("push", " ! [remote rejected] main -> main (pre-receive hook declined)"),
            GitError::Refused(_)
        ));
        assert_eq!(
            classify("fetch", "remote: HTTP Basic: Access denied\nfatal: Authentication failed for 'https://x/'"),
            GitError::Authentication
        );
        assert!(classify("fetch", "fatal: unable to access 'https://x/': Could not resolve host: x").is_transient());
        assert!(matches!(classify("commit", "fatal: boom"), GitError::Failed { .. }));
    }

    #[test]
    fn askpass_answers() {
        let env = |name: &str| match name {
            "SCOPEBOARD_GIT_USERNAME" => Some("bot".to_string()),
            "SCOPEBOARD_GIT_TOKEN" => Some("tok".to_string()),
            _ => None,
        };
        assert_eq!(askpass_reply("Username for 'https://h': ", env), "bot");
        assert_eq!(askpass_reply("Password for 'https://bot@h': ", env), "tok");
        assert_eq!(askpass_reply("Username for 'https://h': ", |_| None), "oauth2");
    }
}
