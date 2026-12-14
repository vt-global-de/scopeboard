//! `board.yml`: name, key, columns and linked code repositories of a project.
//!
//! ```yaml
//! name: Scopeboard
//! key: SB
//! columns:
//!   - id: todo
//!     name: Bereit
//!   - id: in_progress
//!     name: In Arbeit
//!   - id: done
//!     name: Erledigt
//! done: done
//! repos:
//!   - remote: git@git.example.org:applications/scopeboard.git
//!     path: docs/PLAN.md
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_norway::Value;
use thiserror::Error;

use crate::ids::{is_valid_column_id, is_valid_key};
use crate::model::{BoardSettings, ColumnDef, RepoLink, RepoSetting};
use crate::remote::normalize_remote;

#[derive(Debug, Error, PartialEq)]
pub enum BoardError {
    #[error("board.yml ist kein gültiges YAML: {0}")]
    InvalidYaml(String),
    #[error("Der Board-Name darf nicht leer sein.")]
    EmptyName,
    #[error("Der Schlüssel `{0}` ist ungültig (Großbuchstabe, danach bis zu neun Großbuchstaben oder Ziffern).")]
    InvalidKey(String),
    #[error("Das Board braucht mindestens eine Spalte.")]
    NoColumns,
    #[error("Die Spalten-ID `{0}` ist ungültig (Kleinbuchstaben, Ziffern und _).")]
    InvalidColumn(String),
    #[error("Die Spalten-ID `{0}` ist doppelt vergeben.")]
    DuplicateColumn(String),
    #[error("Die Spalte `{0}` braucht einen Namen.")]
    EmptyColumnName(String),
    #[error("Die Erledigt-Spalte `{0}` existiert nicht.")]
    UnknownDoneColumn(String),
    #[error("Das Git-Remote `{0}` wird nicht erkannt.")]
    InvalidRemote(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnFile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepoFile {
    pub remote: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardFile {
    pub name: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default = "default_columns")]
    pub columns: Vec<ColumnFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repos: Vec<RepoFile>,
    /// Further keys, preserved on save.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Default columns of a new board.
pub fn default_columns() -> Vec<ColumnFile> {
    crate::model::STANDARD_COLUMNS
        .iter()
        .map(|(id, name, _)| ColumnFile { id: (*id).into(), name: (*name).into(), limit: None })
        .collect()
}

fn web_url(normalized: &str) -> String {
    format!("https://{normalized}")
}

impl BoardFile {
    pub fn new(name: &str, key: &str, description: &str, repos: Vec<RepoFile>) -> Self {
        BoardFile {
            name: name.trim().to_string(),
            key: key.trim().to_string(),
            description: description.trim().to_string(),
            columns: default_columns(),
            done: None,
            repos,
            extra: BTreeMap::new(),
        }
    }

    pub fn parse(text: &str) -> Result<Self, BoardError> {
        let board: BoardFile = serde_norway::from_str(text).map_err(|e| BoardError::InvalidYaml(e.to_string()))?;
        board.validate()?;
        Ok(board)
    }

    pub fn to_text(&self) -> String {
        serde_norway::to_string(self).unwrap_or_default()
    }

    pub fn validate(&self) -> Result<(), BoardError> {
        if self.name.trim().is_empty() {
            return Err(BoardError::EmptyName);
        }
        if !is_valid_key(&self.key) {
            return Err(BoardError::InvalidKey(self.key.clone()));
        }
        if self.columns.is_empty() {
            return Err(BoardError::NoColumns);
        }
        let mut seen: Vec<&str> = Vec::new();
        for column in &self.columns {
            if !is_valid_column_id(&column.id) {
                return Err(BoardError::InvalidColumn(column.id.clone()));
            }
            if seen.contains(&column.id.as_str()) {
                return Err(BoardError::DuplicateColumn(column.id.clone()));
            }
            if column.name.trim().is_empty() {
                return Err(BoardError::EmptyColumnName(column.id.clone()));
            }
            seen.push(&column.id);
        }
        if let Some(done) = &self.done
            && !seen.contains(&done.as_str())
        {
            return Err(BoardError::UnknownDoneColumn(done.clone()));
        }
        for repo in &self.repos {
            if normalize_remote(&repo.remote).is_none() {
                return Err(BoardError::InvalidRemote(repo.remote.clone()));
            }
        }
        Ok(())
    }

    /// Status counted as done: the configured one or the last column.
    pub fn done_status(&self) -> &str {
        self.done.as_deref().or_else(|| self.columns.last().map(|c| c.id.as_str())).unwrap_or_default()
    }

    pub fn has_column(&self, id: &str) -> bool {
        self.columns.iter().any(|c| c.id == id)
    }

    pub fn first_column(&self) -> &str {
        self.columns.first().map(|c| c.id.as_str()).unwrap_or_default()
    }

    pub fn column_defs(&self) -> Vec<ColumnDef> {
        self.columns.iter().map(|c| ColumnDef { id: c.id.clone(), name: c.name.clone(), limit: c.limit }).collect()
    }

    pub fn repo_links(&self) -> Vec<RepoLink> {
        self.repos
            .iter()
            .map(|r| {
                let normalized = normalize_remote(&r.remote);
                RepoLink {
                    remote: r.remote.clone(),
                    web_url: normalized.as_deref().map(web_url),
                    normalized,
                    path: r.path.clone(),
                }
            })
            .collect()
    }

    pub fn settings(&self) -> BoardSettings {
        BoardSettings {
            name: self.name.clone(),
            key: self.key.clone(),
            description: self.description.clone(),
            columns: self.column_defs(),
            done_status: self.done_status().to_string(),
            repos: self.repos.iter().map(|r| RepoSetting { remote: r.remote.clone(), path: r.path.clone() }).collect(),
        }
    }

    /// Applies edited settings and keeps unknown keys.
    pub fn apply_settings(&mut self, settings: &BoardSettings) -> Result<(), BoardError> {
        let mut next = self.clone();
        next.name = settings.name.trim().to_string();
        next.key = settings.key.trim().to_string();
        next.description = settings.description.trim().to_string();
        next.columns = settings
            .columns
            .iter()
            .map(|c| ColumnFile {
                id: c.id.trim().to_string(),
                name: c.name.trim().to_string(),
                limit: c.limit.filter(|l| *l > 0),
            })
            .collect();
        let done = settings.done_status.trim();
        next.done =
            if done.is_empty() || next.columns.last().is_some_and(|c| c.id == done) { None } else { Some(done.to_string()) };
        next.repos = settings
            .repos
            .iter()
            .filter(|r| !r.remote.trim().is_empty())
            .map(|r| RepoFile {
                remote: r.remote.trim().to_string(),
                path: r.path.as_deref().map(str::trim).filter(|p| !p.is_empty()).map(str::to_string),
            })
            .collect();
        next.validate()?;
        *self = next;
        Ok(())
    }
}

/// Template of a new `SCOPE.md`.
pub fn scope_template(name: &str, description: &str) -> String {
    let description = if description.trim().is_empty() { "Was soll erreicht werden und warum?" } else { description.trim() };
    format!(
        "# {name}\n\n## Ziel\n{description}\n\n## Umfang\n- \n\n## Rahmenbedingungen\n- \n\n## Entscheidungen\n<!-- Datum – Entscheidung – Begründung -->\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_board() {
        let board = BoardFile::parse("name: X\nkey: X\n").unwrap();
        assert_eq!(board.columns.len(), 5);
        assert_eq!(board.done_status(), "done");
        assert_eq!(board.first_column(), "backlog");
        assert_eq!(crate::model::standard_column_names("todo", "Bereit"), Some(("Bereit", "Ready")));
        assert_eq!(crate::model::standard_column_names("todo", "Ready"), Some(("Bereit", "Ready")));
        assert_eq!(crate::model::standard_column_names("todo", "Sprint"), None);
        assert_eq!(crate::model::standard_column_names("done", "Bereit"), None);
    }

    #[test]
    fn round_trip_keeps_extra_keys() {
        let text = "name: Scopeboard\nkey: SB\ncolumns:\n- id: todo\n  name: Bereit\n- id: done\n  name: Erledigt\n  limit: 3\nrepos:\n- remote: git@git.example.org:a/b.git\n  path: PLAN.md\nowner: vt\n";
        let board = BoardFile::parse(text).unwrap();
        assert_eq!(board.extra.get("owner"), Some(&Value::String("vt".into())));
        let again = BoardFile::parse(&board.to_text()).unwrap();
        assert_eq!(again, board);
        let links = board.repo_links();
        assert_eq!(links[0].normalized.as_deref(), Some("git.example.org/a/b"));
        assert_eq!(links[0].web_url.as_deref(), Some("https://git.example.org/a/b"));
    }

    #[test]
    fn validation_errors() {
        assert_eq!(BoardFile::parse("name: ''\nkey: X\n"), Err(BoardError::EmptyName));
        assert_eq!(BoardFile::parse("name: a\nkey: x\n"), Err(BoardError::InvalidKey("x".into())));
        assert_eq!(BoardFile::parse("name: a\nkey: X\ncolumns: []\n"), Err(BoardError::NoColumns));
        assert_eq!(
            BoardFile::parse("name: a\nkey: X\ncolumns:\n- id: a\n  name: A\n- id: a\n  name: B\n"),
            Err(BoardError::DuplicateColumn("a".into()))
        );
        assert_eq!(BoardFile::parse("name: a\nkey: X\ndone: nope\n"), Err(BoardError::UnknownDoneColumn("nope".into())));
        assert_eq!(
            BoardFile::parse("name: a\nkey: X\nrepos:\n- remote: /tmp/x\n"),
            Err(BoardError::InvalidRemote("/tmp/x".into()))
        );
    }

    #[test]
    fn applies_settings() {
        let mut board = BoardFile::new("A", "A", "", vec![]);
        let mut settings = board.settings();
        settings.name = "B".into();
        settings.done_status = "review".into();
        settings.repos.push(RepoSetting { remote: "https://git.example.org/a/b".into(), path: Some(" ".into()) });
        board.apply_settings(&settings).unwrap();
        assert_eq!(board.name, "B");
        assert_eq!(board.done.as_deref(), Some("review"));
        assert_eq!(board.repos[0].path, None);
        settings.key = "bad".into();
        assert!(board.apply_settings(&settings).is_err());
        assert_eq!(board.key, "A");
    }
}
