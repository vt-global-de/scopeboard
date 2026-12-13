//! The planning repository working copy.
//!
//! The working copy always equals the confirmed state of the shared branch:
//! writes commit on top of it and are either pushed (remote mode) or rolled
//! back. Only the write lock of [`crate::Scopeboard`] changes it.

use std::path::{Path, PathBuf};

use scopeboard_core::model::{ChangeSource, CommitInfo};

use crate::config::{Config, GitMode};
use crate::git::{Git, GitError};

/// Trailer naming the origin of a change.
pub const SOURCE_TRAILER: &str = "Scopeboard-Source";

#[derive(Debug, Clone)]
pub struct Repo {
    git: Git,
    dir: PathBuf,
    mode: GitMode,
    branch: String,
    committer_name: String,
    committer_email: String,
}

/// Author of a commit.
#[derive(Debug, Clone)]
pub struct Author {
    pub name: String,
    pub email: String,
}

/// A file change: `None` deletes the file.
pub type FileChange = (String, Option<String>);

fn remote_ref(branch: &str) -> String {
    format!("refs/remotes/origin/{branch}")
}

/// Rejects paths that could leave the repository.
pub fn is_safe_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && part != ".git")
}

impl Repo {
    pub fn new(config: &Config, askpass: Option<PathBuf>) -> Self {
        let dir = config.repo_dir();
        Repo {
            git: Git::new(&dir, config.git_home(), askpass),
            dir,
            mode: config.git_mode.clone(),
            branch: config.branch.clone(),
            committer_name: config.committer_name.clone(),
            committer_email: config.committer_email.clone(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn branch(&self) -> &str {
        &self.branch
    }

    pub fn mode(&self) -> &GitMode {
        &self.mode
    }

    pub fn git(&self) -> &Git {
        &self.git
    }

    /// Prepares the working copy. In remote mode this needs the remote.
    pub async fn open(&self) -> Result<(), GitError> {
        let exists = self.dir.join(".git").is_dir();
        match &self.mode {
            GitMode::Local => {
                if !exists {
                    std::fs::create_dir_all(&self.dir).map_err(|e| GitError::Spawn(e.to_string()))?;
                    self.git.run(&["init", "--quiet", "--initial-branch", &self.branch]).await?;
                    self.seed().await?;
                } else {
                    self.ensure_branch_checked_out().await?;
                    // Leftovers of an interrupted write.
                    self.git.run(&["reset", "--quiet", "--hard", "HEAD"]).await?;
                    self.git.run(&["clean", "--quiet", "-fd"]).await?;
                }
                Ok(())
            }
            GitMode::Remote { url, .. } => {
                // Set when an existing local-mode repository is switched to remote mode.
                let mut adopted_head = None;
                if !exists {
                    let parent = self.dir.parent().unwrap_or(Path::new("/"));
                    std::fs::create_dir_all(parent).map_err(|e| GitError::Spawn(e.to_string()))?;
                    if self.dir.exists() {
                        std::fs::remove_dir_all(&self.dir).map_err(|e| GitError::Spawn(e.to_string()))?;
                    }
                    let dir = self.dir.to_string_lossy().into_owned();
                    self.git.network_in(parent, &["clone", "--quiet", "--no-checkout", url, &dir]).await?;
                } else if self.git.run(&["remote", "get-url", "origin"]).await.is_ok() {
                    self.git.run(&["remote", "set-url", "origin", url]).await?;
                } else {
                    self.ensure_branch_checked_out().await?;
                    adopted_head = self.git.text(&["rev-parse", "--verify", "--quiet", "HEAD"]).await.ok();
                    self.git.run(&["remote", "add", "origin", url]).await?;
                }
                self.fetch().await?;
                match (self.remote_head().await?, adopted_head) {
                    (Some(remote), Some(local)) => {
                        // Never drop local history: the remote must already contain it.
                        let contained = self.git.run(&["merge-base", "--is-ancestor", local.trim(), &remote]).await.is_ok();
                        if !contained {
                            self.git.run(&["remote", "remove", "origin"]).await.ok();
                            return Err(GitError::Diverged(self.branch.clone()));
                        }
                        self.reset_to_remote().await?;
                    }
                    (Some(_), None) => self.reset_to_remote().await?,
                    (None, Some(_)) => {
                        // Empty remote: publish the existing local history.
                        self.git.run(&["reset", "--quiet", "--hard", "HEAD"]).await?;
                        self.git.run(&["clean", "--quiet", "-fd"]).await?;
                        self.push().await?;
                    }
                    (None, None) => {
                        // Empty remote or missing branch: create it.
                        self.git.run(&["checkout", "--quiet", "--orphan", &self.branch]).await.ok();
                        self.git.run(&["reset", "--quiet", "--hard"]).await.ok();
                        self.seed().await?;
                        self.push().await?;
                    }
                }
                Ok(())
            }
        }
    }

    async fn ensure_branch_checked_out(&self) -> Result<(), GitError> {
        let current = self.git.text(&["symbolic-ref", "--quiet", "--short", "HEAD"]).await.unwrap_or_default();
        if current.trim() != self.branch {
            let exists =
                self.git.run(&["rev-parse", "--verify", "--quiet", &format!("refs/heads/{}", self.branch)]).await.is_ok();
            if exists {
                self.git.run(&["checkout", "--quiet", "--force", &self.branch]).await?;
            } else {
                self.git.run(&["checkout", "--quiet", "-b", &self.branch]).await?;
            }
        }
        Ok(())
    }

    async fn seed(&self) -> Result<(), GitError> {
        let readme = "# Planungs-Repo\n\nDieses Repository wird von Scopeboard verwaltet. Jedes Projekt liegt unter `projekte/<projekt>/`:\n\n- `SCOPE.md`: Ziel, Umfang, Rahmenbedingungen und Entscheidungen\n- `board.yml`: Name, Spalten und verknüpfte Code-Repos\n- `tasks/<ID>.md`: eine Karte pro Datei\n";
        self.write_files(&[("README.md".to_string(), Some(readme.to_string()))])?;
        self.commit(
            &Author { name: self.committer_name.clone(), email: self.committer_email.clone() },
            ChangeSource::System,
            "Planungs-Repo angelegt",
            &["README.md".to_string()],
        )
        .await?;
        Ok(())
    }

    pub async fn head(&self) -> Result<String, GitError> {
        Ok(self.git.text(&["rev-parse", "HEAD"]).await?.trim().to_string())
    }

    pub async fn remote_head(&self) -> Result<Option<String>, GitError> {
        match self.git.run(&["rev-parse", "--verify", "--quiet", &remote_ref(&self.branch)]).await {
            Ok(out) => Ok(Some(out.stdout.trim().to_string())),
            Err(GitError::Failed { .. }) => Ok(None),
            Err(other) => Err(other),
        }
    }

    pub async fn fetch(&self) -> Result<(), GitError> {
        let refspec = format!("+refs/heads/{0}:{1}", self.branch, remote_ref(&self.branch));
        match self.git.network(&["fetch", "--quiet", "--prune", "--no-tags", "origin", &refspec]).await {
            Ok(_) => Ok(()),
            // The branch does not exist yet on the remote.
            Err(GitError::Failed { message, .. }) if message.contains("couldn't find remote ref") => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// Moves the working copy to the fetched remote branch.
    pub async fn reset_to_remote(&self) -> Result<(), GitError> {
        self.git.run(&["checkout", "--quiet", "-B", &self.branch, &remote_ref(&self.branch)]).await?;
        self.git.run(&["reset", "--quiet", "--hard", &remote_ref(&self.branch)]).await?;
        self.git.run(&["clean", "--quiet", "-fd"]).await?;
        Ok(())
    }

    /// Discards uncommitted changes and, in local mode, the given commit.
    pub async fn reset_to(&self, commit: &str) -> Result<(), GitError> {
        self.git.run(&["reset", "--quiet", "--hard", commit]).await?;
        self.git.run(&["clean", "--quiet", "-fd"]).await?;
        Ok(())
    }

    pub async fn push(&self) -> Result<(), GitError> {
        let refspec = format!("HEAD:refs/heads/{}", self.branch);
        self.git.network(&["push", "--quiet", "--porcelain", "origin", &refspec]).await?;
        // Keep the remote-tracking ref in step without another fetch.
        let head = self.head().await?;
        self.git.run(&["update-ref", &remote_ref(&self.branch), &head]).await?;
        Ok(())
    }

    pub fn read_file(&self, path: &str) -> Option<String> {
        if !is_safe_path(path) {
            return None;
        }
        std::fs::read_to_string(self.dir.join(path)).ok()
    }

    /// Writes or deletes files in the working copy.
    pub fn write_files(&self, files: &[FileChange]) -> Result<(), GitError> {
        for (path, content) in files {
            if !is_safe_path(path) {
                return Err(GitError::Failed { command: "write".into(), message: format!("unsicherer Pfad {path}") });
            }
            let full = self.dir.join(path);
            match content {
                Some(content) => {
                    if let Some(parent) = full.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| GitError::Spawn(e.to_string()))?;
                    }
                    std::fs::write(&full, content).map_err(|e| GitError::Spawn(e.to_string()))?;
                }
                None => {
                    if full.exists() {
                        std::fs::remove_file(&full).map_err(|e| GitError::Spawn(e.to_string()))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Stages the paths and commits. Returns `None` if nothing changed.
    pub async fn commit(
        &self,
        author: &Author,
        source: ChangeSource,
        message: &str,
        paths: &[String],
    ) -> Result<Option<String>, GitError> {
        let mut args = vec!["add", "--all", "--"];
        args.extend(paths.iter().map(String::as_str));
        self.git.run(&args).await?;
        let staged = self.git.run(&["diff", "--cached", "--quiet"]).await;
        if staged.is_ok() {
            return Ok(None);
        }
        let message = format!("{}\n\n{SOURCE_TRAILER}: {}\n", message.trim(), source.as_str());
        let author_arg = format!("{} <{}>", sanitize_ident(&author.name), sanitize_ident(&author.email));
        let committer_name = format!("user.name={}", sanitize_ident(&self.committer_name));
        let committer_email = format!("user.email={}", sanitize_ident(&self.committer_email));
        self.git
            .run_with_input(
                &[
                    "-c",
                    &committer_name,
                    "-c",
                    &committer_email,
                    "commit",
                    "--quiet",
                    "--no-verify",
                    "--author",
                    &author_arg,
                    "--file",
                    "-",
                ],
                message.as_bytes(),
            )
            .await?;
        Ok(Some(self.head().await?))
    }

    /// Content of a blob or `<rev>:<path>`.
    pub async fn show(&self, object: &str) -> Result<Option<String>, GitError> {
        if object.starts_with('-') {
            return Ok(None);
        }
        match self.git.run(&["cat-file", "blob", object]).await {
            Ok(out) => Ok(Some(out.stdout)),
            Err(GitError::Failed { .. }) => Ok(None),
            Err(other) => Err(other),
        }
    }

    /// Commits touching `path`, newest first, with the blob of `blob_path`
    /// after each commit if requested.
    pub async fn log(&self, path: &str, limit: usize) -> Result<Vec<(CommitInfo, Vec<(String, String)>)>, GitError> {
        let limit = limit.clamp(1, 1000).to_string();
        let format =
            "--format=%x1e%H%x1f%h%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%(trailers:key=Scopeboard-Source,valueonly,separator=%x2c)";
        let out = self.git.text(&["log", "-n", &limit, "--raw", "--no-abbrev", "--no-renames", format, "--", path]).await?;
        Ok(parse_log(&out))
    }
}

fn sanitize_ident(value: &str) -> String {
    value.chars().filter(|c| !matches!(c, '<' | '>' | '\n' | '\r' | '\0')).collect::<String>().trim().to_string()
}

/// Parses `git log --raw` output produced by [`Repo::log`]. Each commit comes
/// with `(path, new blob id)` pairs.
pub fn parse_log(out: &str) -> Vec<(CommitInfo, Vec<(String, String)>)> {
    out.split('\x1e')
        .filter(|record| !record.trim().is_empty())
        .filter_map(|record| {
            let (header, rest) = record.split_once('\n').unwrap_or((record, ""));
            let fields: Vec<&str> = header.split('\x1f').collect();
            if fields.len() < 7 {
                return None;
            }
            let mut files = Vec::new();
            for line in rest.lines() {
                // :100644 100644 <old> <new> M\t<path>
                let Some(line) = line.strip_prefix(':') else { continue };
                let Some((meta, path)) = line.split_once('\t') else { continue };
                let parts: Vec<&str> = meta.split_whitespace().collect();
                if parts.len() >= 4 {
                    files.push((path.to_string(), parts[3].to_string()));
                }
            }
            let info = CommitInfo {
                id: fields[0].to_string(),
                short_id: fields[1].to_string(),
                author: fields[2].to_string(),
                email: fields[3].to_string(),
                time: fields[4].parse().unwrap_or_default(),
                summary: fields[5].to_string(),
                source: fields[6].split(',').next().and_then(ChangeSource::parse),
                files: files.iter().map(|(p, _)| p.clone()).collect(),
            };
            Some((info, files))
        })
        .collect()
}

/// Whether a blob id denotes a deleted file in `--raw` output.
pub fn is_null_blob(id: &str) -> bool {
    id.bytes().all(|b| b == b'0')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_paths() {
        assert!(is_safe_path("projekte/x/tasks/X-1.md"));
        assert!(!is_safe_path("../etc/passwd"));
        assert!(!is_safe_path("/etc/passwd"));
        assert!(!is_safe_path("a//b"));
        assert!(!is_safe_path(".git/config"));
        assert!(!is_safe_path("a/./b"));
    }

    #[test]
    fn parses_raw_log() {
        let out = "\x1eabc123\x1fabc\x1fVT\x1fvt@x\x1f1700000000\x1fKarte X-1 ändern\x1fweb\n\n:100644 100644 1111111111111111111111111111111111111111 2222222222222222222222222222222222222222 M\tprojekte/x/tasks/X-1.md\n\x1edef456\x1fdef\x1fBot\x1fb@x\x1f1690000000\x1fImport\x1f\n\n:000000 100644 0000000000000000000000000000000000000000 3333333333333333333333333333333333333333 A\tprojekte/x/SCOPE.md\n";
        let log = parse_log(out);
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].0.summary, "Karte X-1 ändern");
        assert_eq!(log[0].0.source, Some(ChangeSource::Web));
        assert_eq!(log[0].1, vec![("projekte/x/tasks/X-1.md".to_string(), "2".repeat(40))]);
        assert_eq!(log[1].0.source, None);
        assert_eq!(log[1].0.files, vec!["projekte/x/SCOPE.md"]);
        assert!(is_null_blob("0000000000000000000000000000000000000000"));
    }
}
