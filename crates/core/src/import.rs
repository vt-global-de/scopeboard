//! Import of existing Markdown plans.
//!
//! Checklist items at the top level become cards: unchecked items go to the
//! open column, checked items to the done column. The nearest heading above an
//! item becomes its label, nested lines become its body. The complete plan is
//! proposed as `SCOPE.md`, so nothing is lost.

use crate::card::clean_title;
use crate::model::{ImportPreview, ImportedCard};

struct Item {
    title: String,
    checked: bool,
    label: Option<String>,
    details: Vec<String>,
}

fn task_item(line: &str) -> Option<(bool, String)> {
    let rest = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("+ ")).or_else(|| {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 { line[digits..].strip_prefix(". ").or_else(|| line[digits..].strip_prefix(") ")) } else { None }
    })?;
    let (checked, title) = if let Some(t) = rest.strip_prefix("[ ] ") {
        (false, t)
    } else {
        let t = rest.strip_prefix("[x] ").or_else(|| rest.strip_prefix("[X] "))?;
        (true, t)
    };
    let title = clean_title(title.trim_start_matches("**").trim_end_matches("**"));
    (!title.is_empty()).then_some((checked, title))
}

fn heading(line: &str) -> Option<String> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let text = line[level..].strip_prefix(' ')?.trim().trim_end_matches('#').trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Builds an import preview from a Markdown plan.
pub fn preview(markdown: &str, open_status: &str, done_status: &str) -> ImportPreview {
    let text = markdown.replace("\r\n", "\n");
    let mut items: Vec<Item> = Vec::new();
    let mut label: Option<String> = None;
    let mut in_fence = false;
    let mut current: Option<usize> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            if let Some(index) = current
                && (line.starts_with(' ') || line.starts_with('\t'))
            {
                items[index].details.push(line.to_string());
                continue;
            }
            current = None;
            continue;
        }
        if in_fence {
            if let Some(index) = current {
                items[index].details.push(line.to_string());
            }
            continue;
        }
        if let Some(h) = heading(line) {
            // The document title is not a useful label.
            if !line.starts_with("# ") {
                label = Some(h);
            }
            current = None;
            continue;
        }
        if let Some((checked, title)) = task_item(line) {
            items.push(Item { title, checked, label: label.clone(), details: Vec::new() });
            current = Some(items.len() - 1);
            continue;
        }
        match current {
            Some(index) if line.starts_with(' ') || line.starts_with('\t') => {
                items[index].details.push(line.to_string());
            }
            Some(_) if line.trim().is_empty() => {}
            _ => current = None,
        }
    }
    let cards = items
        .into_iter()
        .map(|item| {
            let indent =
                item.details.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
            let details: Vec<String> = item
                .details
                .iter()
                .map(|l| if l.len() >= indent { l[indent..].to_string() } else { l.trim_start().to_string() })
                .collect();
            let details = details.join("\n").trim().to_string();
            let body = if details.is_empty() { String::new() } else { format!("## Details\n{details}\n") };
            ImportedCard {
                title: item.title,
                status: if item.checked { done_status.to_string() } else { open_status.to_string() },
                labels: item.label.into_iter().collect(),
                body,
            }
        })
        .collect();
    ImportPreview { scope: text, cards }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "# Plan\n\nZiel: alles ordnen.\n\n## Phase 1\n- [x] Repo anlegen\n- [ ] **CI bauen**\n  - Runner prüfen\n  - Cache\n\n```\n- [ ] kein Task\n```\n\n## Phase 2\n1. [ ] Deploy\nText danach\n- normaler Punkt\n";

    #[test]
    fn extracts_cards() {
        let preview = preview(PLAN, "todo", "done");
        assert_eq!(preview.scope, PLAN);
        let titles: Vec<&str> = preview.cards.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, vec!["Repo anlegen", "CI bauen", "Deploy"]);
        assert_eq!(preview.cards[0].status, "done");
        assert_eq!(preview.cards[1].status, "todo");
        assert_eq!(preview.cards[1].labels, vec!["Phase 1"]);
        assert_eq!(preview.cards[1].body, "## Details\n- Runner prüfen\n- Cache\n");
        assert_eq!(preview.cards[2].labels, vec!["Phase 2"]);
        assert_eq!(preview.cards[2].body, "");
    }
}
