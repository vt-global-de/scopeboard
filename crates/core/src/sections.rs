//! Splitting of Markdown bodies into `## ` sections.
//!
//! Sections are the unit of the field-wise merge: two people may change
//! "Arbeitsstand" and "Nächster Schritt" of the same card at the same time.

/// A part of a Markdown body. The preamble before the first heading has no
/// heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub heading: Option<String>,
    /// Complete text of the section including its heading line.
    pub text: String,
}

impl Section {
    /// Text without the heading line, trimmed.
    pub fn content(&self) -> &str {
        match self.heading {
            None => self.text.trim(),
            Some(_) => self.text.split_once('\n').map_or("", |(_, rest)| rest).trim(),
        }
    }
}

fn fence_marker(line: &str) -> Option<&'static str> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    if trimmed.starts_with("```") {
        Some("```")
    } else if trimmed.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

fn heading_of(line: &str) -> Option<String> {
    let rest = line.strip_prefix("## ")?;
    let text = rest.trim().trim_end_matches('#').trim();
    Some(text.to_string())
}

/// Splits a body into its preamble and `## ` sections.
pub fn split(body: &str) -> Vec<Section> {
    let mut sections = vec![Section { heading: None, text: String::new() }];
    let mut fence: Option<&'static str> = None;
    for line in body.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if let Some(open) = fence {
            if fence_marker(bare) == Some(open) {
                fence = None;
            }
        } else if let Some(marker) = fence_marker(bare) {
            fence = Some(marker);
        } else if let Some(heading) = heading_of(bare) {
            sections.push(Section { heading: Some(heading), text: String::new() });
        }
        sections.last_mut().expect("at least the preamble").text.push_str(line);
    }
    sections
}

/// Joins sections, keeping a blank line between them.
pub fn join(sections: &[Section]) -> String {
    let mut out = String::new();
    for (index, section) in sections.iter().enumerate() {
        if section.text.is_empty() {
            continue;
        }
        if !out.is_empty() && index > 0 {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            if !out.ends_with("\n\n") {
                out.push('\n');
            }
        }
        out.push_str(&section.text);
    }
    // Exactly one newline at the end, as after a lossless split.
    let trimmed = out.trim_end_matches('\n').len();
    if trimmed == 0 {
        return String::new();
    }
    out.truncate(trimmed);
    out.push('\n');
    out
}

/// Keys that identify sections uniquely: the heading text, with `#2`, `#3`, …
/// for repeated headings. The preamble has the key `""`.
pub fn keyed(sections: &[Section]) -> Vec<(String, &Section)> {
    let mut seen: Vec<String> = Vec::new();
    sections
        .iter()
        .map(|section| {
            let base = section.heading.clone().unwrap_or_default();
            let count = seen.iter().filter(|s| **s == base).count();
            seen.push(base.clone());
            let key = if count == 0 { base } else { format!("{base}#{}", count + 1) };
            (key, section)
        })
        .collect()
}

/// Content of the first section with the given heading (case-insensitive).
pub fn section_content(body: &str, heading: &str) -> Option<String> {
    split(body)
        .into_iter()
        .find(|s| s.heading.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(heading)))
        .map(|s| s.content().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "\nEinleitung\n\n## Arbeitsstand\nImport beschrieben.\n\n## Nächster Schritt\nPush festlegen.\n\n```\n## kein Abschnitt\n```\n\n## Abnahme\n- [ ] Konflikt\n";

    #[test]
    fn splits_and_joins_losslessly() {
        let sections = split(BODY);
        assert_eq!(sections.len(), 4);
        assert_eq!(sections[0].heading, None);
        assert_eq!(sections[1].heading.as_deref(), Some("Arbeitsstand"));
        assert_eq!(sections[2].heading.as_deref(), Some("Nächster Schritt"));
        assert!(sections[2].text.contains("## kein Abschnitt"));
        assert_eq!(sections[3].content(), "- [ ] Konflikt");
        let joined: String = sections.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, BODY);
        assert_eq!(join(&sections), BODY);
    }

    #[test]
    fn keys_for_duplicates() {
        let sections = split("## A\nx\n## A\ny\n");
        let keys: Vec<String> = keyed(&sections).into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys, vec!["", "A", "A#2"]);
    }

    #[test]
    fn finds_section() {
        assert_eq!(section_content(BODY, "nächster schritt").as_deref(), Some("Push festlegen.\n\n```\n## kein Abschnitt\n```"));
        assert_eq!(section_content(BODY, "Fehlt"), None);
    }

    #[test]
    fn join_adds_separators() {
        let sections =
            vec![Section { heading: None, text: "Intro".into() }, Section { heading: Some("A".into()), text: "## A\nx".into() }];
        assert_eq!(join(&sections), "Intro\n\n## A\nx\n");
    }
}
