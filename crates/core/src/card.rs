//! Card files: YAML front matter followed by a Markdown body.
//!
//! ```text
//! ---
//! id: X-014
//! title: GitLab-Anbindung planen
//! status: in_progress
//! ---
//!
//! ## Arbeitsstand
//! …
//! ```
//!
//! Unknown front matter keys are preserved in their original order.

use serde_norway::{Mapping, Value};
use thiserror::Error;

use crate::ids::is_valid_card_id;
use crate::markdown;
use crate::model::{CardSummary, Checklist};
use crate::sections;

/// Front matter keys managed by Scopeboard.
pub const KNOWN_KEYS: [&str; 5] = ["id", "title", "status", "order", "labels"];
/// Section whose first line is shown on the board.
pub const NEXT_STEP_HEADING: &str = "Nächster Schritt";

#[derive(Debug, Error, PartialEq)]
pub enum CardError {
    #[error("Die Datei beginnt nicht mit YAML-Front-Matter (---).")]
    MissingFrontMatter,
    #[error("Das Front-Matter wird nicht mit --- abgeschlossen.")]
    UnterminatedFrontMatter,
    #[error("Das Front-Matter ist kein gültiges YAML: {0}")]
    InvalidYaml(String),
    #[error("Das Feld `{0}` fehlt oder ist kein Text.")]
    MissingField(&'static str),
    #[error("Die Karten-ID `{0}` ist ungültig.")]
    InvalidId(String),
    #[error("Der Titel darf nicht leer sein.")]
    EmptyTitle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    front: Mapping,
    body: String,
}

fn key(name: &str) -> Value {
    Value::String(name.to_string())
}

fn order_value(order: f64) -> Value {
    if order.is_finite() && order.fract() == 0.0 && order.abs() < 1e15 {
        Value::Number((order as i64).into())
    } else {
        Value::Number(order.into())
    }
}

/// Normalises a title: single line, trimmed.
pub fn clean_title(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Normalises labels: trimmed, without empty entries and duplicates.
pub fn clean_labels(labels: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for label in labels {
        let label = clean_title(label);
        if !label.is_empty() && !out.iter().any(|l| l.eq_ignore_ascii_case(&label)) {
            out.push(label);
        }
    }
    out
}

/// Normalises line endings and makes sure the text ends with a newline.
pub fn clean_body(body: &str) -> String {
    let mut body = body.replace("\r\n", "\n");
    if !body.trim().is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    if body.trim().is_empty() {
        body.clear();
    }
    body
}

impl Card {
    pub fn new(id: &str, title: &str, status: &str, order: f64, labels: &[String], body: &str) -> Self {
        let mut card = Card { front: Mapping::new(), body: String::new() };
        card.front.insert(key("id"), Value::String(id.to_string()));
        card.set_title(title);
        card.set_status(status);
        card.set_order(order);
        card.set_labels(labels);
        card.set_body(body);
        card
    }

    pub fn parse(text: &str) -> Result<Self, CardError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let text = text.replace("\r\n", "\n");
        let rest = text.strip_prefix("---\n").ok_or(CardError::MissingFrontMatter)?;
        let mut offset = 0;
        let mut end = None;
        for line in rest.split_inclusive('\n') {
            let bare = line.trim_end_matches('\n');
            if bare == "---" || bare == "..." {
                end = Some((offset, offset + line.len()));
                break;
            }
            offset += line.len();
        }
        let (yaml_end, body_start) = end.ok_or(CardError::UnterminatedFrontMatter)?;
        let yaml = &rest[..yaml_end];
        let front: Mapping = if yaml.trim().is_empty() {
            Mapping::new()
        } else {
            match serde_norway::from_str::<Value>(yaml) {
                Ok(Value::Mapping(mapping)) => mapping,
                Ok(Value::Null) => Mapping::new(),
                Ok(_) => return Err(CardError::InvalidYaml("kein Schlüssel-Wert-Objekt".into())),
                Err(err) => return Err(CardError::InvalidYaml(err.to_string())),
            }
        };
        let card = Card { front, body: rest[body_start..].to_string() };
        card.validate()?;
        Ok(card)
    }

    pub fn validate(&self) -> Result<(), CardError> {
        let id = self.get_str("id").ok_or(CardError::MissingField("id"))?;
        if !is_valid_card_id(id) {
            return Err(CardError::InvalidId(id.to_string()));
        }
        let title = self.get_str("title").ok_or(CardError::MissingField("title"))?;
        if title.trim().is_empty() {
            return Err(CardError::EmptyTitle);
        }
        self.get_str("status").ok_or(CardError::MissingField("status"))?;
        Ok(())
    }

    pub fn to_text(&self) -> String {
        let yaml = serde_norway::to_string(&self.front).unwrap_or_default();
        let mut out = String::with_capacity(yaml.len() + self.body.len() + 16);
        out.push_str("---\n");
        out.push_str(&yaml);
        if !yaml.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("---\n");
        if !self.body.is_empty() {
            if !self.body.starts_with('\n') {
                out.push('\n');
            }
            out.push_str(&self.body);
            if !self.body.ends_with('\n') {
                out.push('\n');
            }
        }
        out
    }

    fn get_str(&self, name: &str) -> Option<&str> {
        self.front.get(key(name)).and_then(Value::as_str)
    }

    pub fn id(&self) -> &str {
        self.get_str("id").unwrap_or_default()
    }

    pub fn title(&self) -> &str {
        self.get_str("title").unwrap_or_default()
    }

    pub fn status(&self) -> &str {
        self.get_str("status").unwrap_or_default()
    }

    pub fn order(&self) -> Option<f64> {
        self.front.get(key("order")).and_then(Value::as_f64)
    }

    pub fn labels(&self) -> Vec<String> {
        match self.front.get(key("labels")) {
            Some(Value::Sequence(items)) => items
                .iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    Value::Bool(b) => Some(b.to_string()),
                    _ => None,
                })
                .collect(),
            Some(Value::String(s)) => s.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            _ => Vec::new(),
        }
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    pub fn front(&self) -> &Mapping {
        &self.front
    }

    pub fn front_mut(&mut self) -> &mut Mapping {
        &mut self.front
    }

    pub fn set_id(&mut self, id: &str) {
        self.front.insert(key("id"), Value::String(id.to_string()));
    }

    pub fn set_title(&mut self, title: &str) {
        self.front.insert(key("title"), Value::String(clean_title(title)));
    }

    pub fn set_status(&mut self, status: &str) {
        self.front.insert(key("status"), Value::String(status.trim().to_string()));
    }

    pub fn set_order(&mut self, order: f64) {
        self.front.insert(key("order"), order_value(order));
    }

    pub fn set_labels(&mut self, labels: &[String]) {
        let labels = clean_labels(labels);
        if labels.is_empty() {
            self.front.remove(key("labels"));
        } else {
            self.front.insert(key("labels"), Value::Sequence(labels.into_iter().map(Value::String).collect()));
        }
    }

    pub fn set_body(&mut self, body: &str) {
        let body = clean_body(body);
        self.body = if body.is_empty() || body.starts_with('\n') { body } else { format!("\n{body}") };
    }

    pub fn set_body_raw(&mut self, body: String) {
        self.body = body;
    }

    /// Further front matter keys as YAML.
    pub fn extra_yaml(&self) -> String {
        let extra: Mapping = self
            .front
            .iter()
            .filter(|(k, _)| !k.as_str().is_some_and(|k| KNOWN_KEYS.contains(&k)))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if extra.is_empty() { String::new() } else { serde_norway::to_string(&extra).unwrap_or_default() }
    }

    pub fn summary(&self, version: &str) -> CardSummary {
        let (done, total) = markdown::checklist(&self.body);
        let next_step = sections::section_content(&self.body, NEXT_STEP_HEADING)
            .and_then(|text| text.lines().map(str::trim).find(|l| !l.is_empty()).map(markdown::plain_text))
            .filter(|s| !s.is_empty());
        CardSummary {
            id: self.id().to_string(),
            title: self.title().to_string(),
            status: self.status().to_string(),
            order: self.order().unwrap_or(f64::MAX),
            labels: self.labels(),
            checklist: Checklist { done, total },
            next_step,
            version: version.to_string(),
        }
    }
}

/// Default body of a new card.
pub fn card_template() -> String {
    "## Arbeitsstand\n\n## Nächster Schritt\n\n## Abnahme\n- [ ] \n".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = "---\nid: X-014\ntitle: GitLab-Anbindung planen\nstatus: in_progress\n---\n\n## Arbeitsstand\nDer Import vorhandener Pläne ist beschrieben.\n\n## Nächster Schritt\nVerhalten bei abgelehntem Git-Push festlegen.\n\n## Abnahme\n- [ ] Änderungen bleiben bei einem Konflikt erhalten.\n";

    #[test]
    fn parses_concept_example() {
        let card = Card::parse(EXAMPLE).unwrap();
        assert_eq!(card.id(), "X-014");
        assert_eq!(card.title(), "GitLab-Anbindung planen");
        assert_eq!(card.status(), "in_progress");
        assert_eq!(card.order(), None);
        assert!(card.labels().is_empty());
        assert_eq!(card.to_text(), EXAMPLE);
        let summary = card.summary("abc");
        assert_eq!(summary.checklist, Checklist { done: 0, total: 1 });
        assert_eq!(summary.next_step.as_deref(), Some("Verhalten bei abgelehntem Git-Push festlegen."));
    }

    #[test]
    fn preserves_unknown_keys() {
        let text = "---\nid: X-1\ntitle: T\nstatus: todo\nowner: vt\nlabels: [a, b]\n---\nText\n";
        let mut card = Card::parse(text).unwrap();
        assert_eq!(card.labels(), vec!["a", "b"]);
        card.set_status("done");
        card.set_order(2.5);
        let out = card.to_text();
        assert!(out.contains("owner: vt"));
        assert!(out.contains("order: 2.5"));
        assert_eq!(card.extra_yaml(), "owner: vt\n");
        let reparsed = Card::parse(&out).unwrap();
        assert_eq!(reparsed.status(), "done");
        assert_eq!(reparsed.order(), Some(2.5));
        // Writing separates front matter and body with a blank line.
        assert_eq!(reparsed.body(), "\nText\n");
    }

    #[test]
    fn rejects_invalid_files() {
        assert_eq!(Card::parse("# kein Front Matter"), Err(CardError::MissingFrontMatter));
        assert_eq!(Card::parse("---\nid: X-1\n"), Err(CardError::UnterminatedFrontMatter));
        assert_eq!(Card::parse("---\ntitle: a\nstatus: b\n---\n"), Err(CardError::MissingField("id")));
        assert_eq!(Card::parse("---\nid: ../x\ntitle: a\nstatus: b\n---\n"), Err(CardError::InvalidId("../x".into())));
        assert!(matches!(Card::parse("---\nid: [\n---\n"), Err(CardError::InvalidYaml(_))));
    }

    #[test]
    fn new_card_round_trip() {
        let card = Card::new("X-2", "  Neue   Karte ", "todo", 3.0, &["Infra".into(), "infra".into(), " ".into()], "## A\nx");
        let text = card.to_text();
        assert_eq!(text, "---\nid: X-2\ntitle: Neue Karte\nstatus: todo\norder: 3\nlabels:\n- Infra\n---\n\n## A\nx\n");
        assert_eq!(Card::parse(&text).unwrap(), card);
    }

    #[test]
    fn accepts_crlf_and_bom() {
        let text = "\u{feff}---\r\nid: X-3\r\ntitle: T\r\nstatus: todo\r\n---\r\nA\r\n";
        let card = Card::parse(text).unwrap();
        assert_eq!(card.body(), "A\n");
    }
}
