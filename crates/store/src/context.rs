//! Project context for AI sessions: scope, board and cards as one document.

use scopeboard_core::model::ProjectContext;

use crate::snapshot::ProjectState;

/// Builds the context document. Open cards come with their full text, done
/// cards only with their title, so a fresh session sees what matters next.
pub fn project_context(state: &ProjectState, head: &str) -> ProjectContext {
    let mut md = String::new();
    let name = state.name();
    md.push_str(&format!("# Projektkontext: {name}\n\n"));
    md.push_str(&format!(
        "Projekt `{}` im Scopeboard-Planungs-Repo, Stand `{}`. Karten liegen unter `projekte/{}/tasks/<ID>.md`.\n\n",
        state.slug,
        head.get(..12).unwrap_or(head),
        state.slug
    ));
    if let Some(board) = &state.board {
        let columns: Vec<String> = board.columns.iter().map(|c| format!("`{}` ({})", c.id, c.name)).collect();
        md.push_str(&format!("Spalten: {}. Erledigt-Status: `{}`.\n", columns.join(", "), board.done_status()));
        if !board.repos.is_empty() {
            let repos: Vec<String> = board.repos.iter().map(|r| format!("`{}`", r.remote)).collect();
            md.push_str(&format!("Verknüpfte Code-Repos: {}.\n", repos.join(", ")));
        }
        md.push('\n');
    }
    md.push_str("## Scope\n\n");
    match state.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(scope) => {
            // Shift headings so the scope nests below this section.
            for line in scope.lines() {
                if line.starts_with('#') {
                    md.push_str("##");
                }
                md.push_str(line);
                md.push('\n');
            }
        }
        None => md.push_str("_Noch kein Scope beschrieben._\n"),
    }
    md.push('\n');

    let done_status = state.board.as_ref().map(|b| b.done_status().to_string()).unwrap_or_default();
    let column_name = |id: &str| {
        state
            .board
            .as_ref()
            .and_then(|b| b.columns.iter().find(|c| c.id == id))
            .map_or_else(|| id.to_string(), |c| c.name.clone())
    };
    let column_index =
        |id: &str| state.board.as_ref().and_then(|b| b.columns.iter().position(|c| c.id == id)).unwrap_or(usize::MAX);
    let mut open: Vec<_> = state.cards.values().filter(|c| c.card.status() != done_status).collect();
    // Work in progress first: later columns are closer to done.
    open.sort_by(|a, b| {
        column_index(b.card.status())
            .cmp(&column_index(a.card.status()))
            .then(a.card.order().unwrap_or(f64::MAX).total_cmp(&b.card.order().unwrap_or(f64::MAX)))
    });
    md.push_str(&format!("## Offene Karten ({})\n\n", open.len()));
    for entry in &open {
        let card = &entry.card;
        md.push_str(&format!("### {} · {} ({})\n", card.id(), card.title(), column_name(card.status())));
        let labels = card.labels();
        if !labels.is_empty() {
            md.push_str(&format!("Labels: {}\n", labels.join(", ")));
        }
        let body = card.body().trim();
        if !body.is_empty() {
            md.push('\n');
            for line in body.lines() {
                if line.starts_with('#') {
                    md.push_str("##");
                }
                md.push_str(line);
                md.push('\n');
            }
        }
        md.push('\n');
    }
    let done: Vec<_> = state.cards.values().filter(|c| c.card.status() == done_status).collect();
    if !done.is_empty() {
        md.push_str(&format!("## Erledigte Karten ({})\n\n", done.len()));
        for entry in done {
            md.push_str(&format!("- {} · {}\n", entry.card.id(), entry.card.title()));
        }
        md.push('\n');
    }
    md.push_str(
        "## Arbeitsweise\n\nArbeitsstand und nächsten Schritt auf der betroffenen Karte festhalten, erledigte Punkte abhaken, Folgeaufgaben als neue Karten anlegen und projektweite Entscheidungen mit Begründung im Scope unter „Entscheidungen“ ergänzen.\n",
    );
    ProjectContext { project: state.slug.clone(), head: head.to_string(), markdown: md }
}
