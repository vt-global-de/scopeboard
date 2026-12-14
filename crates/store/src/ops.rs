//! Write operations.
//!
//! An operation records the intent of a change together with the version it
//! started from. It is applied to the current state on every attempt, so a
//! rejected push or a stored draft can be retried on a newer base and
//! concurrent changes are merged field by field.

use serde::{Deserialize, Serialize};

use scopeboard_core::board::{BoardFile, RepoFile, scope_template};
use scopeboard_core::card::{Card, card_template, clean_title};
use scopeboard_core::ids::{format_card_id, is_valid_key, is_valid_slug};
use scopeboard_core::merge::{merge_cards, merge_documents, merge_whole};
use scopeboard_core::model::{BoardSettings, CardInput, CardPatch, ConflictResolution, FieldConflict, ImportedCard, NewProject};
use scopeboard_core::remote::normalize_remote;
use scopeboard_core::{BOARD_FILE, SCOPE_FILE, blob_id, card_path, project_dir};

use crate::repo::FileChange;
use crate::snapshot::{ProjectState, Snapshot};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CardChange {
    /// Complete new content.
    Full(CardInput),
    /// Only the given fields.
    Patch(CardPatch),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Operation {
    CreateProject {
        project: NewProject,
    },
    UpdateBoard {
        project: String,
        base_version: String,
        settings: BoardSettings,
    },
    UpdateScope {
        project: String,
        base_version: Option<String>,
        content: String,
    },
    CreateCard {
        project: String,
        input: CardInput,
    },
    UpdateCard {
        project: String,
        card: String,
        base_version: String,
        change: CardChange,
    },
    DeleteCard {
        project: String,
        card: String,
        base_version: String,
    },
    /// Restores an older version of a card on top of the current one.
    RestoreCard {
        project: String,
        card: String,
        base_version: String,
        from_version: String,
    },
    Import {
        project: String,
        scope: Option<String>,
        cards: Vec<ImportedCard>,
    },
}

impl Operation {
    pub fn project(&self) -> &str {
        match self {
            Operation::CreateProject { project } => &project.slug,
            Operation::UpdateBoard { project, .. }
            | Operation::UpdateScope { project, .. }
            | Operation::CreateCard { project, .. }
            | Operation::UpdateCard { project, .. }
            | Operation::DeleteCard { project, .. }
            | Operation::RestoreCard { project, .. }
            | Operation::Import { project, .. } => project,
        }
    }

    pub fn target(&self) -> Option<String> {
        match self {
            Operation::UpdateCard { card, .. } | Operation::DeleteCard { card, .. } | Operation::RestoreCard { card, .. } => {
                Some(card.clone())
            }
            Operation::UpdateScope { .. } => Some(SCOPE_FILE.into()),
            Operation::UpdateBoard { .. } => Some(BOARD_FILE.into()),
            _ => None,
        }
    }

    /// Human readable description, also used for drafts.
    pub fn describe(&self) -> String {
        match self {
            Operation::CreateProject { project } => format!("Projekt „{}“ anlegen", project.name.trim()),
            Operation::UpdateBoard { .. } => "Board-Einstellungen ändern".into(),
            Operation::UpdateScope { .. } => "Scope ändern".into(),
            Operation::CreateCard { input, .. } => format!("Karte „{}“ anlegen", clean_title(&input.title)),
            Operation::UpdateCard { card, change, .. } => match change {
                CardChange::Patch(CardPatch { status: Some(status), title: None, body: None, labels: None, .. }) => {
                    format!("Karte {card} nach `{status}` verschieben")
                }
                CardChange::Patch(CardPatch { status: None, title: None, body: None, labels: None, order: Some(_) }) => {
                    format!("Karte {card} umsortieren")
                }
                _ => format!("Karte {card} ändern"),
            },
            Operation::DeleteCard { card, .. } => format!("Karte {card} löschen"),
            Operation::RestoreCard { card, .. } => format!("Ältere Fassung von {card} wiederherstellen"),
            Operation::Import { cards, .. } => format!("{} Karten importieren", cards.len()),
        }
    }
}

/// Reads blobs of earlier versions.
pub trait BlobSource {
    fn blob(&self, id: &str) -> Option<String>;
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum OpError {
    #[error("Das Projekt `{0}` existiert nicht.")]
    UnknownProject(String),
    #[error("Das Projekt `{0}` existiert bereits.")]
    ProjectExists(String),
    #[error("Die Karte `{0}` existiert nicht.")]
    UnknownCard(String),
    #[error("Die Ausgangsversion `{0}` ist unbekannt.")]
    UnknownVersion(String),
    #[error("Das Board von `{0}` ist ungültig und muss zuerst repariert werden.")]
    InvalidBoard(String),
    #[error("{0}")]
    Invalid(String),
}

/// Result of applying an operation to a snapshot.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    pub files: Vec<FileChange>,
    pub message: String,
    pub conflicts: Vec<FieldConflict>,
    pub merged: bool,
    pub card_id: Option<String>,
    /// Path whose new blob id is reported back.
    pub version_path: Option<String>,
    /// Version of the current document for conflict reports.
    pub current_version: Option<String>,
}

impl Applied {
    pub fn version(&self) -> Option<String> {
        let path = self.version_path.as_ref()?;
        self.files
            .iter()
            .find(|(p, _)| p == path)
            .and_then(|(_, content)| content.as_ref())
            .map(|content| blob_id(content.as_bytes()))
    }
}

fn project<'a>(snapshot: &'a Snapshot, slug: &str) -> Result<&'a ProjectState, OpError> {
    snapshot.project(slug).ok_or_else(|| OpError::UnknownProject(slug.to_string()))
}

fn board(state: &ProjectState) -> Result<&BoardFile, OpError> {
    state.board.as_ref().ok_or_else(|| OpError::InvalidBoard(state.slug.clone()))
}

fn check_status(board: &BoardFile, status: &str) -> Result<(), OpError> {
    if board.has_column(status) {
        Ok(())
    } else {
        Err(OpError::Invalid(format!("Der Status `{status}` ist keine Spalte dieses Boards.")))
    }
}

fn check_title(title: &str) -> Result<(), OpError> {
    let title = clean_title(title);
    if title.is_empty() {
        return Err(OpError::Invalid("Der Titel darf nicht leer sein.".into()));
    }
    if title.chars().count() > 200 {
        return Err(OpError::Invalid("Der Titel darf höchstens 200 Zeichen lang sein.".into()));
    }
    Ok(())
}

fn check_size(text: &str) -> Result<(), OpError> {
    if text.len() > 512 * 1024 {
        return Err(OpError::Invalid("Der Text ist zu groß (höchstens 512 KiB).".into()));
    }
    Ok(())
}

fn check_order(order: Option<f64>) -> Result<(), OpError> {
    match order {
        Some(o) if !o.is_finite() || o.abs() > 1e12 => Err(OpError::Invalid("Ungültige Position.".into())),
        _ => Ok(()),
    }
}

fn apply_change(base: &Card, change: &CardChange) -> Card {
    let mut card = base.clone();
    match change {
        CardChange::Full(input) => {
            card.set_title(&input.title);
            card.set_status(&input.status);
            card.set_labels(&input.labels);
            card.set_body(&input.body);
            if let Some(order) = input.order {
                card.set_order(order);
            }
        }
        CardChange::Patch(patch) => {
            if let Some(title) = &patch.title {
                card.set_title(title);
            }
            if let Some(status) = &patch.status {
                card.set_status(status);
            }
            if let Some(labels) = &patch.labels {
                card.set_labels(labels);
            }
            if let Some(body) = &patch.body {
                card.set_body(body);
            }
            if let Some(order) = patch.order {
                card.set_order(order);
            }
        }
    }
    card
}

fn validate_change(board: &BoardFile, change: &CardChange) -> Result<(), OpError> {
    match change {
        CardChange::Full(input) => {
            check_title(&input.title)?;
            check_status(board, input.status.trim())?;
            check_size(&input.body)?;
            check_order(input.order)
        }
        CardChange::Patch(patch) => {
            if let Some(title) = &patch.title {
                check_title(title)?;
            }
            if let Some(status) = &patch.status {
                check_status(board, status.trim())?;
            }
            if let Some(body) = &patch.body {
                check_size(body)?;
            }
            check_order(patch.order)
        }
    }
}

fn repo_files(repos: &[scopeboard_core::model::RepoSetting]) -> Result<Vec<RepoFile>, OpError> {
    repos
        .iter()
        .filter(|r| !r.remote.trim().is_empty())
        .map(|r| {
            if normalize_remote(&r.remote).is_none() {
                return Err(OpError::Invalid(format!("Das Git-Remote `{}` wird nicht erkannt.", r.remote.trim())));
            }
            Ok(RepoFile {
                remote: r.remote.trim().to_string(),
                path: r.path.as_deref().map(str::trim).filter(|p| !p.is_empty()).map(str::to_string),
            })
        })
        .collect()
}

impl Operation {
    /// Applies the operation to the current state.
    pub fn apply(
        &self,
        snapshot: &Snapshot,
        blobs: &dyn BlobSource,
        resolutions: &[ConflictResolution],
    ) -> Result<Applied, OpError> {
        match self {
            Operation::CreateProject { project: new } => {
                let slug = new.slug.trim();
                if !is_valid_slug(slug) {
                    return Err(OpError::Invalid(format!(
                        "Der Kurzname `{slug}` ist ungültig (Kleinbuchstaben, Ziffern und Bindestriche)."
                    )));
                }
                if snapshot.project(slug).is_some() {
                    return Err(OpError::ProjectExists(slug.to_string()));
                }
                let name = clean_title(&new.name);
                if name.is_empty() {
                    return Err(OpError::Invalid("Der Projektname darf nicht leer sein.".into()));
                }
                let key = new.key.trim().to_ascii_uppercase();
                if !is_valid_key(&key) {
                    return Err(OpError::Invalid(format!(
                        "Der Schlüssel `{key}` ist ungültig (Großbuchstabe, danach bis zu neun Großbuchstaben oder Ziffern)."
                    )));
                }
                // Card ids must stay unambiguous across projects.
                if let Some(other) =
                    snapshot.projects.values().find(|p| p.board.as_ref().is_some_and(|b| b.key.eq_ignore_ascii_case(&key)))
                {
                    return Err(OpError::Invalid(format!(
                        "Das Kartenpräfix `{key}` verwendet schon das Projekt `{}`. Bitte ein anderes wählen.",
                        other.slug
                    )));
                }
                let board = BoardFile::new(&name, &key, &new.description, repo_files(&new.repos)?);
                board.validate().map_err(|e| OpError::Invalid(e.to_string()))?;
                check_size(&new.scope)?;
                let scope = if new.scope.trim().is_empty() {
                    scope_template(&name, &new.description)
                } else {
                    scopeboard_core::card::clean_body(&new.scope)
                };
                let dir = project_dir(slug);
                Ok(Applied {
                    files: vec![
                        (format!("{dir}/{BOARD_FILE}"), Some(board.to_text())),
                        (format!("{dir}/{SCOPE_FILE}"), Some(scope)),
                        (format!("{dir}/tasks/.gitkeep"), Some(String::new())),
                    ],
                    message: format!("Projekt „{name}“ angelegt"),
                    ..Default::default()
                })
            }

            Operation::UpdateBoard { project: slug, base_version, settings } => {
                let state = project(snapshot, slug)?;
                let path = format!("{}/{BOARD_FILE}", project_dir(slug));
                // A broken board may be replaced without a merge.
                let current = blobs_current(snapshot, state);
                let mut base_board = if base_version == &state.board_version || state.board.is_none() {
                    state.board.clone().unwrap_or_else(|| BoardFile::new(&settings.name, &settings.key, "", vec![]))
                } else {
                    let text = blobs.blob(base_version).ok_or_else(|| OpError::UnknownVersion(base_version.clone()))?;
                    BoardFile::parse(&text).map_err(|e| OpError::Invalid(e.to_string()))?
                };
                let base_text = base_board.to_text();
                base_board.apply_settings(settings).map_err(|e| OpError::Invalid(e.to_string()))?;
                let ours = base_board.to_text();
                let theirs = current.unwrap_or_else(|| base_text.clone());
                let out = merge_whole("board", "Board-Einstellungen", &base_text, &ours, &theirs, resolutions);
                // Cards in removed columns would disappear from the board.
                if out.is_clean() {
                    let merged = BoardFile::parse(&out.merged).map_err(|e| OpError::Invalid(e.to_string()))?;
                    let orphaned: Vec<&str> =
                        state.cards.values().filter(|c| !merged.has_column(c.card.status())).map(|c| c.card.id()).collect();
                    if !orphaned.is_empty() {
                        return Err(OpError::Invalid(format!(
                            "Spalten mit Karten können nicht entfernt werden: {}",
                            orphaned.join(", ")
                        )));
                    }
                }
                Ok(Applied {
                    merged: out.is_clean() && theirs != base_text,
                    current_version: Some(state.board_version.clone()),
                    conflicts: out.conflicts,
                    files: vec![(path.clone(), Some(out.merged))],
                    message: format!("Board „{}“ geändert", settings.name.trim()),
                    version_path: Some(path),
                    ..Default::default()
                })
            }

            Operation::UpdateScope { project: slug, base_version, content } => {
                let state = project(snapshot, slug)?;
                check_size(content)?;
                let path = format!("{}/{SCOPE_FILE}", project_dir(slug));
                let ours = scopeboard_core::card::clean_body(content);
                let theirs = state.scope.clone().unwrap_or_default();
                let base = match base_version.as_deref().filter(|v| !v.is_empty()) {
                    Some(v) if Some(v) == state.scope_version.as_deref() => theirs.clone(),
                    Some(v) => blobs.blob(v).ok_or_else(|| OpError::UnknownVersion(v.to_string()))?,
                    None => String::new(),
                };
                let out = merge_documents(&base, &ours, &theirs, resolutions);
                Ok(Applied {
                    merged: out.is_clean() && theirs != base,
                    current_version: state.scope_version.clone(),
                    conflicts: out.conflicts,
                    files: vec![(path.clone(), Some(out.merged))],
                    message: format!("Scope von „{}“ geändert", state.name()),
                    version_path: Some(path),
                    ..Default::default()
                })
            }

            Operation::CreateCard { project: slug, input } => {
                let state = project(snapshot, slug)?;
                let board = board(state)?;
                let status = if input.status.trim().is_empty() {
                    board.first_column().to_string()
                } else {
                    input.status.trim().to_string()
                };
                validate_change(board, &CardChange::Full(CardInput { status: status.clone(), ..input.clone() }))?;
                let id = format_card_id(&board.key, state.next_card_number(&board.key));
                let order = input.order.unwrap_or_else(|| state.next_order(&status));
                let body = if input.body.trim().is_empty() { card_template() } else { input.body.clone() };
                let card = Card::new(&id, &input.title, &status, order, &input.labels, &body);
                let path = card_path(slug, &id);
                Ok(Applied {
                    files: vec![(path.clone(), Some(card.to_text()))],
                    message: format!("Karte {id} „{}“ angelegt", card.title()),
                    card_id: Some(id),
                    version_path: Some(path),
                    ..Default::default()
                })
            }

            Operation::UpdateCard { project: slug, card: id, base_version, change } => {
                let state = project(snapshot, slug)?;
                let board = board(state)?;
                validate_change(board, change)?;
                let current = state.cards.get(id).ok_or_else(|| OpError::UnknownCard(id.clone()))?;
                let base = if base_version == &current.version {
                    current.card.clone()
                } else {
                    let text = blobs.blob(base_version).ok_or_else(|| OpError::UnknownVersion(base_version.clone()))?;
                    Card::parse(&text).map_err(|e| OpError::Invalid(e.to_string()))?
                };
                let ours = apply_change(&base, change);
                let out = merge_cards(Some(&base), &ours, &current.card, resolutions);
                let path = card_path(slug, id);
                Ok(Applied {
                    merged: out.is_clean() && base != current.card,
                    current_version: Some(current.version.clone()),
                    conflicts: out.conflicts,
                    files: vec![(path.clone(), Some(out.merged.to_text()))],
                    message: format!("Karte {id} „{}“ geändert", out.merged.title()),
                    card_id: Some(id.clone()),
                    version_path: Some(path),
                })
            }

            Operation::RestoreCard { project: slug, card: id, base_version, from_version } => {
                let state = project(snapshot, slug)?;
                let text = blobs.blob(from_version).ok_or_else(|| OpError::UnknownVersion(from_version.clone()))?;
                let old = Card::parse(&text).map_err(|e| OpError::Invalid(e.to_string()))?;
                if old.id() != id {
                    return Err(OpError::Invalid("Die Fassung gehört zu einer anderen Karte.".into()));
                }
                let path = card_path(slug, id);
                match state.cards.get(id) {
                    // Restore a deleted card.
                    None => Ok(Applied {
                        files: vec![(path.clone(), Some(old.to_text()))],
                        message: format!("Karte {id} wiederhergestellt"),
                        card_id: Some(id.clone()),
                        version_path: Some(path),
                        ..Default::default()
                    }),
                    Some(current) => {
                        let base = if base_version == &current.version {
                            current.card.clone()
                        } else {
                            let text = blobs.blob(base_version).ok_or_else(|| OpError::UnknownVersion(base_version.clone()))?;
                            Card::parse(&text).map_err(|e| OpError::Invalid(e.to_string()))?
                        };
                        let out = merge_cards(Some(&base), &old, &current.card, resolutions);
                        Ok(Applied {
                            merged: out.is_clean() && base != current.card,
                            current_version: Some(current.version.clone()),
                            conflicts: out.conflicts,
                            files: vec![(path.clone(), Some(out.merged.to_text()))],
                            message: format!("Ältere Fassung von {id} wiederhergestellt"),
                            card_id: Some(id.clone()),
                            version_path: Some(path),
                        })
                    }
                }
            }

            Operation::DeleteCard { project: slug, card: id, base_version } => {
                let state = project(snapshot, slug)?;
                let current = state.cards.get(id).ok_or_else(|| OpError::UnknownCard(id.clone()))?;
                let mut conflicts = Vec::new();
                if &current.version != base_version
                    && !resolutions.iter().any(|r| r.field == "delete" && r.side == scopeboard_core::model::MergeSide::Ours)
                {
                    conflicts.push(FieldConflict {
                        field: "delete".into(),
                        label: "Karte wurde inzwischen geändert".into(),
                        base: None,
                        ours: Some("löschen".into()),
                        theirs: Some(current.card.to_text()),
                    });
                }
                Ok(Applied {
                    files: vec![(card_path(slug, id), None)],
                    message: format!("Karte {id} „{}“ gelöscht", current.card.title()),
                    conflicts,
                    current_version: Some(current.version.clone()),
                    card_id: Some(id.clone()),
                    ..Default::default()
                })
            }

            Operation::Import { project: slug, scope, cards } => {
                let state = project(snapshot, slug)?;
                let board = board(state)?;
                if cards.len() > 500 {
                    return Err(OpError::Invalid("Höchstens 500 Karten pro Import.".into()));
                }
                let mut files = Vec::new();
                let first_number = state.next_card_number(&board.key);
                let mut orders: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
                for (number, imported) in (first_number..).zip(cards) {
                    let status = if board.has_column(&imported.status) {
                        imported.status.clone()
                    } else {
                        board.first_column().to_string()
                    };
                    check_title(&imported.title)?;
                    check_size(&imported.body)?;
                    let order = orders.entry(status.clone()).or_insert_with(|| state.next_order(&status) - 1.0);
                    *order += 1.0;
                    let id = format_card_id(&board.key, number);
                    let card = Card::new(&id, &imported.title, &status, *order, &imported.labels, &imported.body);
                    files.push((card_path(slug, &id), Some(card.to_text())));
                }
                if let Some(scope) = scope.as_deref().filter(|s| !s.trim().is_empty()) {
                    check_size(scope)?;
                    let existing = state.scope.clone().unwrap_or_default();
                    let content = if existing.trim().is_empty() {
                        scopeboard_core::card::clean_body(scope)
                    } else {
                        format!("{}\n\n## Importierter Plan\n\n{}", existing.trim_end(), scopeboard_core::card::clean_body(scope))
                    };
                    files.push((format!("{}/{SCOPE_FILE}", project_dir(slug)), Some(content)));
                }
                if files.is_empty() {
                    return Err(OpError::Invalid("Der Import enthält weder Karten noch einen Plan.".into()));
                }
                Ok(Applied {
                    message: format!("{} Karten in „{}“ importiert", cards.len(), state.name()),
                    files,
                    ..Default::default()
                })
            }
        }
    }
}

fn blobs_current(_snapshot: &Snapshot, state: &ProjectState) -> Option<String> {
    state.board.as_ref().map(BoardFile::to_text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::CardEntry;
    use std::collections::{BTreeMap, HashMap};

    struct Blobs(HashMap<String, String>);
    impl BlobSource for Blobs {
        fn blob(&self, id: &str) -> Option<String> {
            self.0.get(id).cloned()
        }
    }

    fn snapshot_with(cards: &[Card]) -> (Snapshot, Blobs) {
        let board = BoardFile::new("Projekt X", "X", "", vec![]);
        let mut blobs = HashMap::new();
        let mut map = BTreeMap::new();
        for card in cards {
            let text = card.to_text();
            let version = blob_id(text.as_bytes());
            blobs.insert(version.clone(), text);
            map.insert(card.id().to_string(), CardEntry { card: card.clone(), version });
        }
        let state = ProjectState {
            slug: "x".into(),
            board_version: blob_id(board.to_text().as_bytes()),
            board: Some(board),
            scope: Some("# X\n".into()),
            scope_version: Some(blob_id(b"# X\n")),
            cards: map,
            problems: vec![],
            last_change: None,
        };
        let mut projects = BTreeMap::new();
        projects.insert("x".to_string(), state);
        (Snapshot { head: "h".into(), projects }, Blobs(blobs))
    }

    #[test]
    fn creates_cards_with_next_id() {
        let (snapshot, blobs) = snapshot_with(&[Card::new("X-007", "a", "todo", 4.0, &[], "")]);
        let op = Operation::CreateCard {
            project: "x".into(),
            input: CardInput { title: "Neu".into(), status: "todo".into(), ..Default::default() },
        };
        let applied = op.apply(&snapshot, &blobs, &[]).unwrap();
        assert_eq!(applied.card_id.as_deref(), Some("X-008"));
        let (path, content) = &applied.files[0];
        assert_eq!(path, "projekte/x/tasks/X-008.md");
        let card = Card::parse(content.as_deref().unwrap()).unwrap();
        assert_eq!(card.order(), Some(5.0));
        assert!(card.body().contains("## Nächster Schritt"));
    }

    #[test]
    fn rejects_unknown_status() {
        let (snapshot, blobs) = snapshot_with(&[]);
        let op = Operation::CreateCard {
            project: "x".into(),
            input: CardInput { title: "Neu".into(), status: "nope".into(), ..Default::default() },
        };
        assert!(matches!(op.apply(&snapshot, &blobs, &[]), Err(OpError::Invalid(_))));
    }

    #[test]
    fn patch_on_old_base_merges() {
        let base = Card::new("X-001", "a", "todo", 1.0, &[], "## Arbeitsstand\nalt\n");
        let base_version = blob_id(base.to_text().as_bytes());
        let mut current = base.clone();
        current.set_body("## Arbeitsstand\nneu\n");
        let (snapshot, mut blobs) = snapshot_with(&[current]);
        blobs.0.insert(base_version.clone(), base.to_text());
        let op = Operation::UpdateCard {
            project: "x".into(),
            card: "X-001".into(),
            base_version,
            change: CardChange::Patch(CardPatch { status: Some("in_progress".into()), ..Default::default() }),
        };
        let applied = op.apply(&snapshot, &blobs, &[]).unwrap();
        assert!(applied.conflicts.is_empty());
        assert!(applied.merged);
        let card = Card::parse(applied.files[0].1.as_deref().unwrap()).unwrap();
        assert_eq!(card.status(), "in_progress");
        assert!(card.body().contains("neu"));
    }

    #[test]
    fn delete_of_changed_card_conflicts() {
        let card = Card::new("X-001", "a", "todo", 1.0, &[], "");
        let (snapshot, blobs) = snapshot_with(&[card]);
        let op = Operation::DeleteCard { project: "x".into(), card: "X-001".into(), base_version: "old".into() };
        assert_eq!(op.apply(&snapshot, &blobs, &[]).unwrap().conflicts.len(), 1);
        let resolved = op
            .apply(
                &snapshot,
                &blobs,
                &[ConflictResolution { field: "delete".into(), side: scopeboard_core::model::MergeSide::Ours }],
            )
            .unwrap();
        assert!(resolved.conflicts.is_empty());
    }

    #[test]
    fn imports_cards() {
        let (snapshot, blobs) = snapshot_with(&[Card::new("X-001", "a", "todo", 1.0, &[], "")]);
        let op = Operation::Import {
            project: "x".into(),
            scope: Some("# Alter Plan\n".into()),
            cards: vec![
                ImportedCard { title: "Eins".into(), status: "todo".into(), labels: vec![], body: String::new() },
                ImportedCard { title: "Zwei".into(), status: "unbekannt".into(), labels: vec![], body: String::new() },
            ],
        };
        let applied = op.apply(&snapshot, &blobs, &[]).unwrap();
        let paths: Vec<&str> = applied.files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, vec!["projekte/x/tasks/X-002.md", "projekte/x/tasks/X-003.md", "projekte/x/SCOPE.md"]);
        let scope = applied.files[2].1.as_deref().unwrap();
        assert!(scope.starts_with("# X\n\n## Importierter Plan"));
        let first = Card::parse(applied.files[0].1.as_deref().unwrap()).unwrap();
        assert_eq!(first.order(), Some(2.0));
        let second = Card::parse(applied.files[1].1.as_deref().unwrap()).unwrap();
        assert_eq!(second.status(), "backlog");
    }

    #[test]
    fn project_creation_validates() {
        let (snapshot, blobs) = snapshot_with(&[]);
        let mut new = NewProject {
            name: "Neues Projekt".into(),
            slug: "neu".into(),
            key: "np".into(),
            description: String::new(),
            repos: vec![],
            scope: String::new(),
        };
        let applied = Operation::CreateProject { project: new.clone() }.apply(&snapshot, &blobs, &[]).unwrap();
        assert!(applied.files[0].1.as_deref().unwrap().contains("key: NP"));
        new.slug = "x".into();
        assert_eq!(
            Operation::CreateProject { project: new.clone() }.apply(&snapshot, &blobs, &[]),
            Err(OpError::ProjectExists("x".into()))
        );
        // The key of project `x` is taken, regardless of case.
        new.slug = "anderes".into();
        new.key = "x".into();
        let taken = Operation::CreateProject { project: new.clone() }.apply(&snapshot, &blobs, &[]);
        match taken {
            Err(OpError::Invalid(message)) => assert!(message.contains("Kartenpräfix"), "{message}"),
            other => panic!("expected a taken key, got {other:?}"),
        }
        new.key = "np".into();
        new.slug = "Bad Slug".into();
        assert!(Operation::CreateProject { project: new }.apply(&snapshot, &blobs, &[]).is_err());
    }

    #[test]
    fn board_update_keeps_columns_with_cards() {
        let (snapshot, blobs) = snapshot_with(&[Card::new("X-001", "a", "review", 1.0, &[], "")]);
        let state = snapshot.project("x").unwrap();
        let mut settings = state.board.as_ref().unwrap().settings();
        settings.columns.retain(|c| c.id != "review");
        let op = Operation::UpdateBoard { project: "x".into(), base_version: state.board_version.clone(), settings };
        assert!(matches!(op.apply(&snapshot, &blobs, &[]), Err(OpError::Invalid(_))));
    }

    #[test]
    fn operation_json_round_trip() {
        let op = Operation::UpdateCard {
            project: "x".into(),
            card: "X-1".into(),
            base_version: "v".into(),
            change: CardChange::Patch(CardPatch { status: Some("done".into()), ..Default::default() }),
        };
        let json = serde_json::to_string(&op).unwrap();
        assert_eq!(serde_json::from_str::<Operation>(&json).unwrap(), op);
        assert_eq!(op.describe(), "Karte X-1 nach `done` verschieben");
    }
}
