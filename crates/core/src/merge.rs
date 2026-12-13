//! Field-wise three-way merge of cards and Markdown documents.
//!
//! Every front matter key and every `## ` section is a field. A field changed
//! on one side only is taken from that side; a field changed identically on
//! both sides is taken once; a field changed differently on both sides is a
//! conflict unless a [`ConflictResolution`] chooses a side.

use serde_norway::{Mapping, Value};

use crate::card::Card;
use crate::model::{ConflictResolution, FieldConflict, MergeSide};
use crate::sections::{self, Section};

#[derive(Debug, Clone, PartialEq)]
pub struct MergeOutput<T> {
    pub merged: T,
    pub conflicts: Vec<FieldConflict>,
}

impl<T> MergeOutput<T> {
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }
}

/// Fields that never produce a conflict; the own change wins.
const SILENT_FIELDS: [&str; 1] = ["order"];

enum Pick<T> {
    Value(Option<T>),
    Conflict,
}

fn pick<T: Clone, E: Fn(&T, &T) -> bool>(base: Option<&T>, ours: Option<&T>, theirs: Option<&T>, eq: E) -> Pick<T> {
    let same = |a: Option<&T>, b: Option<&T>| match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => eq(a, b),
        _ => false,
    };
    if same(ours, theirs) || same(base, theirs) {
        Pick::Value(ours.cloned())
    } else if same(base, ours) {
        Pick::Value(theirs.cloned())
    } else {
        Pick::Conflict
    }
}

fn resolution_for(resolutions: &[ConflictResolution], field: &str) -> Option<MergeSide> {
    resolutions.iter().find(|r| r.field == field).map(|r| r.side)
}

fn yaml_text(value: Option<&Value>) -> Option<String> {
    value.map(|v| match v {
        Value::String(s) => s.clone(),
        other => serde_norway::to_string(other).unwrap_or_default().trim().to_string(),
    })
}

fn field_label(key: &str) -> String {
    match key {
        "title" => "Titel".into(),
        "status" => "Status".into(),
        "labels" => "Labels".into(),
        "id" => "ID".into(),
        other => format!("Feld „{other}“"),
    }
}

fn merge_front(
    base: &Mapping,
    ours: &Mapping,
    theirs: &Mapping,
    resolutions: &[ConflictResolution],
    conflicts: &mut Vec<FieldConflict>,
) -> Mapping {
    let mut keys: Vec<Value> = theirs.keys().cloned().collect();
    for k in ours.keys() {
        if !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    let mut merged = Mapping::new();
    for k in keys {
        let name = k.as_str().map(str::to_string).unwrap_or_else(|| yaml_text(Some(&k)).unwrap_or_default());
        let (b, o, t) = (base.get(&k), ours.get(&k), theirs.get(&k));
        let value = match pick(b, o, t, |a, b| a == b) {
            Pick::Value(v) => v,
            Pick::Conflict if SILENT_FIELDS.contains(&name.as_str()) => o.cloned(),
            Pick::Conflict => match resolution_for(resolutions, &name) {
                Some(MergeSide::Ours) => o.cloned(),
                Some(MergeSide::Theirs) => t.cloned(),
                None => {
                    conflicts.push(FieldConflict {
                        field: name.clone(),
                        label: field_label(&name),
                        base: yaml_text(b),
                        ours: yaml_text(o),
                        theirs: yaml_text(t),
                    });
                    t.cloned()
                }
            },
        };
        if let Some(value) = value {
            merged.insert(k, value);
        }
    }
    merged
}

fn section_label(key: &str) -> String {
    if key.is_empty() { "Einleitung".into() } else { format!("Abschnitt „{key}“") }
}

fn merge_sections(
    base: &str,
    ours: &str,
    theirs: &str,
    resolutions: &[ConflictResolution],
    conflicts: &mut Vec<FieldConflict>,
) -> String {
    if ours == theirs || base == theirs {
        return ours.to_string();
    }
    if base == ours {
        return theirs.to_string();
    }
    let (base_s, ours_s, theirs_s) = (sections::split(base), sections::split(ours), sections::split(theirs));
    let (base_k, ours_k, theirs_k) = (sections::keyed(&base_s), sections::keyed(&ours_s), sections::keyed(&theirs_s));
    let find = |list: &[(String, &Section)], key: &str| list.iter().find(|(k, _)| k == key).map(|(_, s)| (*s).clone());

    // Order: theirs, with own new sections inserted after their predecessor.
    let mut order: Vec<String> = theirs_k.iter().map(|(k, _)| k.clone()).collect();
    for (index, (key, _)) in ours_k.iter().enumerate() {
        if order.contains(key) {
            continue;
        }
        let after = ours_k[..index].iter().rev().find_map(|(k, _)| order.iter().position(|o| o == k));
        match after {
            Some(pos) => order.insert(pos + 1, key.clone()),
            None => order.insert(0, key.clone()),
        }
    }

    let mut merged: Vec<Section> = Vec::new();
    for key in order {
        let (b, o, t) = (find(&base_k, &key), find(&ours_k, &key), find(&theirs_k, &key));
        let field = format!("section:{key}");
        let eq = |a: &Section, b: &Section| a.text.trim_end() == b.text.trim_end();
        let value = match pick(b.as_ref(), o.as_ref(), t.as_ref(), eq) {
            Pick::Value(v) => v,
            Pick::Conflict => match resolution_for(resolutions, &field) {
                Some(MergeSide::Ours) => o.clone(),
                Some(MergeSide::Theirs) => t.clone(),
                None => {
                    conflicts.push(FieldConflict {
                        field,
                        label: section_label(&key),
                        base: b.as_ref().map(|s| s.text.trim_end().to_string()),
                        ours: o.as_ref().map(|s| s.text.trim_end().to_string()),
                        theirs: t.as_ref().map(|s| s.text.trim_end().to_string()),
                    });
                    t.clone()
                }
            },
        };
        if let Some(section) = value {
            merged.push(section);
        }
    }
    let joined = sections::join(&merged);
    // Keep the leading blank line convention of card bodies.
    if theirs.starts_with('\n') && !joined.is_empty() && !joined.starts_with('\n') { format!("\n{joined}") } else { joined }
}

/// Merges two changed versions of a card. `base` is the version both sides
/// started from; `None` if it is unknown.
pub fn merge_cards(base: Option<&Card>, ours: &Card, theirs: &Card, resolutions: &[ConflictResolution]) -> MergeOutput<Card> {
    let empty = Mapping::new();
    let base_front = base.map_or(&empty, Card::front);
    let base_body = base.map_or("", Card::body);
    let mut conflicts = Vec::new();
    let front = merge_front(base_front, ours.front(), theirs.front(), resolutions, &mut conflicts);
    let body = merge_sections(base_body, ours.body(), theirs.body(), resolutions, &mut conflicts);
    let mut merged = theirs.clone();
    *merged.front_mut() = front;
    merged.set_body_raw(body);
    MergeOutput { merged, conflicts }
}

/// Merges two changed versions of a Markdown document section by section.
pub fn merge_documents(base: &str, ours: &str, theirs: &str, resolutions: &[ConflictResolution]) -> MergeOutput<String> {
    let mut conflicts = Vec::new();
    let merged = merge_sections(base, ours, theirs, resolutions, &mut conflicts);
    MergeOutput { merged, conflicts }
}

/// Merges whole files without inner structure (for example `board.yml`).
pub fn merge_whole(
    field: &str,
    label: &str,
    base: &str,
    ours: &str,
    theirs: &str,
    resolutions: &[ConflictResolution],
) -> MergeOutput<String> {
    match pick(Some(&base), Some(&ours), Some(&theirs), |a, b| a == b) {
        Pick::Value(v) => MergeOutput { merged: v.unwrap_or(theirs).to_string(), conflicts: Vec::new() },
        Pick::Conflict => match resolution_for(resolutions, field) {
            Some(MergeSide::Ours) => MergeOutput { merged: ours.to_string(), conflicts: Vec::new() },
            Some(MergeSide::Theirs) => MergeOutput { merged: theirs.to_string(), conflicts: Vec::new() },
            None => MergeOutput {
                merged: theirs.to_string(),
                conflicts: vec![FieldConflict {
                    field: field.to_string(),
                    label: label.to_string(),
                    base: Some(base.to_string()),
                    ours: Some(ours.to_string()),
                    theirs: Some(theirs.to_string()),
                }],
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(status: &str, body: &str) -> Card {
        Card::new("X-1", "Titel", status, 1.0, &[], body)
    }

    const BODY: &str = "## Arbeitsstand\nalt\n\n## Nächster Schritt\nweiter\n";

    #[test]
    fn status_and_text_merge() {
        // Dashboard moves the card, VS Code edits the work state.
        let base = card("todo", BODY);
        let ours = card("in_progress", BODY);
        let theirs = card("todo", "## Arbeitsstand\nneu\n\n## Nächster Schritt\nweiter\n");
        let out = merge_cards(Some(&base), &ours, &theirs, &[]);
        assert!(out.is_clean());
        assert_eq!(out.merged.status(), "in_progress");
        assert!(out.merged.body().contains("neu"));
    }

    #[test]
    fn different_sections_merge() {
        let base = card("todo", BODY);
        let ours = card("todo", "## Arbeitsstand\nmeins\n\n## Nächster Schritt\nweiter\n");
        let theirs = card("todo", "## Arbeitsstand\nalt\n\n## Nächster Schritt\ndeins\n");
        let out = merge_cards(Some(&base), &ours, &theirs, &[]);
        assert!(out.is_clean(), "{:?}", out.conflicts);
        assert!(out.merged.body().contains("meins"));
        assert!(out.merged.body().contains("deins"));
    }

    #[test]
    fn conflicting_status() {
        let base = card("todo", BODY);
        let ours = card("done", BODY);
        let theirs = card("in_progress", BODY);
        let out = merge_cards(Some(&base), &ours, &theirs, &[]);
        assert_eq!(out.conflicts.len(), 1);
        let conflict = &out.conflicts[0];
        assert_eq!(conflict.field, "status");
        assert_eq!(conflict.ours.as_deref(), Some("done"));
        assert_eq!(conflict.theirs.as_deref(), Some("in_progress"));
        assert_eq!(conflict.base.as_deref(), Some("todo"));

        let resolved =
            merge_cards(Some(&base), &ours, &theirs, &[ConflictResolution { field: "status".into(), side: MergeSide::Ours }]);
        assert!(resolved.is_clean());
        assert_eq!(resolved.merged.status(), "done");
    }

    #[test]
    fn conflicting_section() {
        let base = card("todo", BODY);
        let ours = card("todo", "## Arbeitsstand\nA\n\n## Nächster Schritt\nweiter\n");
        let theirs = card("todo", "## Arbeitsstand\nB\n\n## Nächster Schritt\nweiter\n");
        let out = merge_cards(Some(&base), &ours, &theirs, &[]);
        assert_eq!(out.conflicts.len(), 1);
        assert_eq!(out.conflicts[0].field, "section:Arbeitsstand");
        assert_eq!(out.conflicts[0].label, "Abschnitt „Arbeitsstand“");
    }

    #[test]
    fn order_never_conflicts() {
        let base = card("todo", BODY);
        let mut ours = base.clone();
        ours.set_order(5.0);
        let mut theirs = base.clone();
        theirs.set_order(7.0);
        let out = merge_cards(Some(&base), &ours, &theirs, &[]);
        assert!(out.is_clean());
        assert_eq!(out.merged.order(), Some(5.0));
    }

    #[test]
    fn added_sections_keep_position() {
        let base = "## A\na\n\n## C\nc\n";
        let ours = "## A\na\n\n## B\nb\n\n## C\nc\n";
        let theirs = "## A\na\n\n## C\nc2\n\n## D\nd\n";
        let out = merge_documents(base, ours, theirs, &[]);
        assert!(out.is_clean());
        assert_eq!(out.merged, "## A\na\n\n## B\nb\n\n## C\nc2\n\n## D\nd\n");
    }

    #[test]
    fn deletion_against_change_conflicts() {
        let base = "## A\na\n\n## B\nb\n";
        let ours = "## A\na\n";
        let theirs = "## A\na\n\n## B\nb2\n";
        let out = merge_documents(base, ours, theirs, &[]);
        assert_eq!(out.conflicts.len(), 1);
        assert_eq!(out.conflicts[0].ours, None);
        let unchanged_delete = merge_documents(base, ours, "## A\nx\n\n## B\nb\n", &[]);
        assert!(unchanged_delete.is_clean());
        assert_eq!(unchanged_delete.merged, "## A\nx\n");
    }

    #[test]
    fn whole_file_merge() {
        assert!(merge_whole("board", "Board", "a", "b", "a", &[]).is_clean());
        assert_eq!(merge_whole("board", "Board", "a", "b", "a", &[]).merged, "b");
        assert_eq!(merge_whole("board", "Board", "a", "a", "c", &[]).merged, "c");
        assert_eq!(merge_whole("board", "Board", "a", "b", "c", &[]).conflicts.len(), 1);
    }
}
