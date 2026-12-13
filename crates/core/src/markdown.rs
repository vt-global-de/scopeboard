//! Markdown rendering and checklist handling.
//!
//! Raw HTML in plans is shown as text and links are limited to safe schemes,
//! so rendered plans can be inserted into the page without further
//! sanitising. Task list items become checkboxes with a `data-task` index that
//! [`toggle_task`] understands.

use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, html};

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH
}

fn safe_url(url: &str) -> bool {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    match lower.split_once(':') {
        // A colon before any slash, question mark or hash denotes a scheme.
        Some((scheme, _)) if !scheme.contains(['/', '?', '#']) => {
            matches!(scheme, "http" | "https" | "mailto")
        }
        _ => true,
    }
}

/// Renders Markdown to HTML that is safe to insert into the page.
///
/// With `interactive`, task checkboxes are enabled for toggling.
pub fn render(markdown: &str, interactive: bool) -> String {
    let mut task = 0usize;
    let events = Parser::new_ext(markdown, options()).map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::TaskListMarker(checked) => {
            let index = task;
            task += 1;
            Event::InlineHtml(CowStr::from(format!(
                "<input type=\"checkbox\" class=\"task\" data-task=\"{index}\"{}{}> ",
                if checked { " checked" } else { "" },
                if interactive { "" } else { " disabled" },
            )))
        }
        Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
            let dest_url = if safe_url(&dest_url) { dest_url } else { CowStr::from("#") };
            Event::Start(Tag::Link { link_type, dest_url, title, id })
        }
        Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
            let dest_url = if safe_url(&dest_url) { dest_url } else { CowStr::from("#") };
            Event::Start(Tag::Image { link_type, dest_url, title, id })
        }
        other => other,
    });
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events);
    out
}

/// Number of checked and total task list items.
pub fn checklist(markdown: &str) -> (u32, u32) {
    let mut done = 0;
    let mut total = 0;
    for event in Parser::new_ext(markdown, options()) {
        if let Event::TaskListMarker(checked) = event {
            total += 1;
            if checked {
                done += 1;
            }
        }
    }
    (done, total)
}

/// Toggles the task list item with the given index. Returns `None` if there is
/// no such item.
pub fn toggle_task(markdown: &str, index: usize) -> Option<String> {
    let range = Parser::new_ext(markdown, options())
        .into_offset_iter()
        .filter(|(event, _)| matches!(event, Event::TaskListMarker(_)))
        .nth(index)
        .map(|(_, range)| range)?;
    let line_start = markdown[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = markdown[line_start..].find('\n').map_or(markdown.len(), |i| line_start + i);
    let line = &markdown[line_start..line_end];
    let offset = [("[ ]", "[x]"), ("[x]", "[ ]"), ("[X]", "[ ]")]
        .iter()
        .filter_map(|(from, to)| line.find(from).map(|pos| (pos, *to)))
        .min_by_key(|(pos, _)| *pos)?;
    let (pos, replacement) = offset;
    let absolute = line_start + pos;
    let mut out = String::with_capacity(markdown.len());
    out.push_str(&markdown[..absolute]);
    out.push_str(replacement);
    out.push_str(&markdown[absolute + 3..]);
    Some(out)
}

/// Plain text of a Markdown snippet, for compact previews.
pub fn plain_text(markdown: &str) -> String {
    let mut out = String::new();
    for event in Parser::new_ext(markdown, options()) {
        match event {
            Event::Text(text) | Event::Code(text) => out.push_str(&text),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            Event::End(_) if !out.ends_with(' ') && !out.is_empty() => out.push(' '),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_raw_html() {
        let html = render("Hallo <script>alert(1)</script>\n\n<div onclick=x>a</div>", false);
        assert!(!html.contains("<script>"));
        assert!(!html.contains("<div"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn neutralises_unsafe_links() {
        let html = render("[a](javascript:alert(1)) [b](https://example.org) [c](./rel.md) ![i](data:x)", false);
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("data:x"));
        assert!(html.contains("https://example.org"));
        assert!(html.contains("./rel.md"));
    }

    #[test]
    fn renders_tasks() {
        let md = "- [ ] eins\n- [x] zwei\n";
        let html = render(md, true);
        assert!(html.contains("data-task=\"0\""));
        assert!(html.contains("data-task=\"1\" checked"));
        assert!(!html.contains("disabled"));
        assert!(render(md, false).contains("disabled"));
        assert_eq!(checklist(md), (1, 2));
    }

    #[test]
    fn toggles_tasks() {
        let md = "## Abnahme\n- [ ] eins\n- [x] zwei [ ] text\n\n```\n- [ ] code\n```\n* [X] drei\n";
        let once = toggle_task(md, 0).unwrap();
        assert!(once.contains("- [x] eins"));
        let twice = toggle_task(&once, 1).unwrap();
        assert!(twice.contains("- [ ] zwei [ ] text"));
        let third = toggle_task(md, 2).unwrap();
        assert!(third.contains("* [ ] drei"));
        assert!(third.contains("- [ ] code"));
        assert_eq!(toggle_task(md, 3), None);
        assert_eq!(checklist(md), (2, 3));
    }

    #[test]
    fn plain_text_preview() {
        assert_eq!(plain_text("**Fett** und `code`\nzweite Zeile"), "Fett und code zweite Zeile");
    }
}
