//! Parsed state of the planning repository at one commit.

use std::collections::BTreeMap;
use std::path::Path;

use scopeboard_core::board::BoardFile;
use scopeboard_core::card::Card;
use scopeboard_core::ids::{is_valid_card_id, is_valid_slug, parse_card_id};
use scopeboard_core::model::{BoardView, CardDetail, ColumnCount, CommitInfo, DocumentView, ProjectSummary};
use scopeboard_core::{BOARD_FILE, PROJECTS_DIR, SCOPE_FILE, TASKS_DIR, blob_id, card_path};

#[derive(Debug, Clone)]
pub struct CardEntry {
    pub card: Card,
    pub version: String,
}

#[derive(Debug, Clone)]
pub struct ProjectState {
    pub slug: String,
    /// `None` if `board.yml` is missing or invalid (see `problems`).
    pub board: Option<BoardFile>,
    pub board_version: String,
    pub scope: Option<String>,
    pub scope_version: Option<String>,
    pub cards: BTreeMap<String, CardEntry>,
    pub problems: Vec<String>,
    pub last_change: Option<CommitInfo>,
}

impl ProjectState {
    pub fn name(&self) -> String {
        self.board.as_ref().map_or_else(|| self.slug.clone(), |b| b.name.clone())
    }

    /// Next free card number for the board key.
    pub fn next_card_number(&self, key: &str) -> u32 {
        self.cards.keys().filter_map(|id| parse_card_id(id)).filter(|(k, _)| *k == key).map(|(_, n)| n).max().unwrap_or(0) + 1
    }

    /// Position after the last card of a column.
    pub fn next_order(&self, status: &str) -> f64 {
        self.cards.values().filter(|c| c.card.status() == status).filter_map(|c| c.card.order()).fold(0.0_f64, f64::max).floor()
            + 1.0
    }

    pub fn summary(&self) -> ProjectSummary {
        let (name, key, description, columns, done_status, repos) = match &self.board {
            Some(board) => (
                board.name.clone(),
                board.key.clone(),
                board.description.clone(),
                board.column_defs(),
                board.done_status().to_string(),
                board.repo_links(),
            ),
            None => (self.slug.clone(), String::new(), String::new(), Vec::new(), String::new(), Vec::new()),
        };
        let counts = columns
            .iter()
            .map(|c| ColumnCount {
                id: c.id.clone(),
                name: c.name.clone(),
                count: self.cards.values().filter(|e| e.card.status() == c.id).count() as u32,
            })
            .collect();
        ProjectSummary {
            slug: self.slug.clone(),
            name,
            key,
            description,
            columns: counts,
            total: self.cards.len() as u32,
            done: self.cards.values().filter(|e| e.card.status() == done_status).count() as u32,
            repos,
            last_change: self.last_change.clone(),
            problems: self.problems.len() as u32,
        }
    }

    pub fn board_view(&self, head: &str) -> BoardView {
        let board = self.board.as_ref();
        let mut cards: Vec<_> = self.cards.values().map(|e| e.card.summary(&e.version)).collect();
        cards.sort_by(|a, b| a.order.total_cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        BoardView {
            slug: self.slug.clone(),
            name: self.name(),
            key: board.map(|b| b.key.clone()).unwrap_or_default(),
            description: board.map(|b| b.description.clone()).unwrap_or_default(),
            columns: board.map(BoardFile::column_defs).unwrap_or_default(),
            done_status: board.map(|b| b.done_status().to_string()).unwrap_or_default(),
            cards,
            repos: board.map(BoardFile::repo_links).unwrap_or_default(),
            board_version: self.board_version.clone(),
            head: head.to_string(),
            problems: self.problems.clone(),
        }
    }

    pub fn card_detail(&self, id: &str, head: &str) -> Option<CardDetail> {
        let entry = self.cards.get(id)?;
        Some(card_detail(&self.slug, &entry.card, &entry.version, head))
    }

    pub fn scope_view(&self, head: &str) -> DocumentView {
        DocumentView {
            project: self.slug.clone(),
            content: self.scope.clone().unwrap_or_default(),
            version: self.scope_version.clone().unwrap_or_default(),
            head: head.to_string(),
        }
    }
}

pub fn card_detail(project: &str, card: &Card, version: &str, head: &str) -> CardDetail {
    CardDetail {
        project: project.to_string(),
        id: card.id().to_string(),
        title: card.title().to_string(),
        status: card.status().to_string(),
        order: card.order().unwrap_or(0.0),
        labels: card.labels(),
        body: card.body().trim_start_matches('\n').to_string(),
        extra: card.extra_yaml(),
        version: version.to_string(),
        path: card_path(project, card.id()),
        head: head.to_string(),
    }
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub head: String,
    pub projects: BTreeMap<String, ProjectState>,
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

impl Snapshot {
    /// Reads all projects from the working copy.
    pub fn load(repo_dir: &Path, head: &str) -> Self {
        let mut projects = BTreeMap::new();
        let root = repo_dir.join(PROJECTS_DIR);
        let Ok(entries) = std::fs::read_dir(&root) else {
            return Snapshot { head: head.to_string(), projects };
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else { continue };
            if !file_type.is_dir() {
                continue;
            }
            let slug = entry.file_name().to_string_lossy().into_owned();
            if !is_valid_slug(&slug) {
                continue;
            }
            projects.insert(slug.clone(), load_project(&entry.path(), &slug));
        }
        Snapshot { head: head.to_string(), projects }
    }

    pub fn project(&self, slug: &str) -> Option<&ProjectState> {
        self.projects.get(slug)
    }
}

fn load_project(dir: &Path, slug: &str) -> ProjectState {
    let mut problems = Vec::new();
    let board_text = read(&dir.join(BOARD_FILE));
    let board_version = board_text.as_deref().map(|t| blob_id(t.as_bytes())).unwrap_or_default();
    let board = match board_text.as_deref().map(BoardFile::parse) {
        Some(Ok(board)) => Some(board),
        Some(Err(err)) => {
            problems.push(format!("{BOARD_FILE}: {err}"));
            None
        }
        None => {
            problems.push(format!("{BOARD_FILE} fehlt."));
            None
        }
    };
    let scope = read(&dir.join(SCOPE_FILE));
    let scope_version = scope.as_deref().map(|t| blob_id(t.as_bytes()));
    let mut cards = BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir(dir.join(TASKS_DIR)) {
        let mut names: Vec<_> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in names {
            let Some(stem) = name.strip_suffix(".md") else { continue };
            let path = format!("{TASKS_DIR}/{name}");
            let Some(text) = read(&dir.join(TASKS_DIR).join(&name)) else { continue };
            match Card::parse(&text) {
                Ok(card) if card.id() != stem => {
                    problems.push(format!("{path}: Die ID `{}` passt nicht zum Dateinamen.", card.id()));
                }
                Ok(card) => {
                    if let Some(board) = &board
                        && !board.has_column(card.status())
                    {
                        problems.push(format!("{path}: Der Status `{}` ist keine Spalte des Boards.", card.status()));
                    }
                    cards.insert(stem.to_string(), CardEntry { card, version: blob_id(text.as_bytes()) });
                }
                Err(err) => problems.push(format!("{path}: {err}")),
            }
            if !is_valid_card_id(stem) {
                problems.push(format!("{path}: Der Dateiname ist keine gültige Karten-ID."));
            }
        }
    }
    ProjectState { slug: slug.to_string(), board, board_version, scope, scope_version, cards, problems, last_change: None }
}
