//! Interface languages: German (source) and English.
//!
//! Texts stay German in the code and are wrapped in [`t`] or [`tf`]; the
//! English table in [`en`] translates them. A test checks that every wrapped
//! text has a translation and that no translation is unused. Messages from
//! the server (errors) are translated with [`translate_message`], whose
//! patterns use `{}` for the variable parts.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;

use leptos::prelude::*;

mod en;

pub const LANG_COOKIE: &str = "scopeboard_lang";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    De,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::De, Lang::En];

    pub fn code(self) -> &'static str {
        match self {
            Lang::De => "de",
            Lang::En => "en",
        }
    }

    pub fn parse(code: &str) -> Option<Lang> {
        match code.trim().to_ascii_lowercase().as_str() {
            "de" => Some(Lang::De),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    /// Name of the language in itself, for the switch.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::De => "Deutsch",
            Lang::En => "English",
        }
    }

    /// First supported language of an `Accept-Language` header, by weight.
    pub fn from_accept_language(header: &str) -> Option<Lang> {
        let mut options: Vec<(f32, Lang)> = header
            .split(',')
            .filter_map(|part| {
                let mut pieces = part.trim().split(';');
                let tag = pieces.next()?.trim();
                let quality = pieces.find_map(|p| p.trim().strip_prefix("q=").and_then(|q| q.parse::<f32>().ok())).unwrap_or(1.0);
                let primary = tag.split('-').next()?;
                Lang::parse(primary).map(|lang| (quality, lang))
            })
            .collect();
        options.sort_by(|a, b| b.0.total_cmp(&a.0));
        options.first().map(|(_, lang)| *lang)
    }
}

/// Language of the current page or request.
pub fn lang() -> Lang {
    use_context::<Lang>().unwrap_or_else(resolve)
}

/// Determines the language: cookie, then account, then browser, then English.
pub fn resolve() -> Lang {
    #[cfg(feature = "ssr")]
    {
        let from_cookie = crate::prefs::read_cookie(LANG_COOKIE).and_then(|v| Lang::parse(&v));
        from_cookie
            .or_else(|| crate::api::ssr::request_auth().user.and_then(|u| u.language).and_then(|l| Lang::parse(&l)))
            .or_else(|| {
                use_context::<http::request::Parts>()
                    .and_then(|parts| parts.headers.get(http::header::ACCEPT_LANGUAGE)?.to_str().ok().map(str::to_string))
                    .and_then(|header| Lang::from_accept_language(&header))
            })
            .unwrap_or(Lang::En)
    }
    #[cfg(all(feature = "hydrate", not(feature = "ssr")))]
    {
        // The server rendered the page in the resolved language.
        document()
            .document_element()
            .and_then(|root| root.get_attribute("lang"))
            .and_then(|l| Lang::parse(&l))
            .unwrap_or(Lang::En)
    }
    #[cfg(not(any(feature = "ssr", feature = "hydrate")))]
    {
        Lang::En
    }
}

static EN: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| en::TEXTS.iter().copied().collect());

/// Translates a fixed text into the given language.
pub fn translate(lang: Lang, de: &'static str) -> &'static str {
    match lang {
        Lang::De => de,
        Lang::En => EN.get(de).copied().unwrap_or(de),
    }
}

/// Display name of a board column. Standard columns that keep their
/// standard name appear in the given language; other names stay as written.
pub fn column_name_in(lang: Lang, id: &str, name: &str) -> String {
    match scopeboard_core::model::standard_column_names(id, name) {
        Some((de, _)) if lang == Lang::De => de.to_string(),
        Some((_, en)) => en.to_string(),
        None => name.to_string(),
    }
}

/// Display name of a board column in the current language.
pub fn column_name(id: &str, name: &str) -> String {
    column_name_in(lang(), id, name)
}

/// A fixed interface text in the current language.
pub fn t(de: &'static str) -> &'static str {
    translate(lang(), de)
}

/// A text with placeholders `{0}`, `{1}` … in the current language.
pub fn tf(de: &'static str, args: &[&dyn Display]) -> String {
    fill(t(de), args)
}

fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = template.to_string();
    for (index, arg) in args.iter().enumerate() {
        out = out.replace(&format!("{{{index}}}"), &arg.to_string());
    }
    out
}

/// Translates a message produced by the server, whose variable parts are
/// matched by the `{}` placeholders of [`en::MESSAGES`]. Unknown messages
/// stay as they are.
pub fn translate_message(lang: Lang, message: &str) -> String {
    if lang == Lang::De {
        return message.to_string();
    }
    for (de, en) in en::MESSAGES {
        if let Some(parts) = match_pattern(de, message) {
            let mut pieces = en.split("{}");
            let mut out = pieces.next().unwrap_or_default().to_string();
            for (index, piece) in pieces.enumerate() {
                out.push_str(parts.get(index).map(String::as_str).unwrap_or_default());
                out.push_str(piece);
            }
            return out;
        }
    }
    message.to_string()
}

/// Matches `message` against a pattern with `{}` wildcards and returns the
/// variable parts.
fn match_pattern(pattern: &str, message: &str) -> Option<Vec<String>> {
    let pieces: Vec<&str> = pattern.split("{}").collect();
    if pieces.len() == 1 {
        return (pattern == message).then(Vec::new);
    }
    let mut rest = message.strip_prefix(pieces[0])?;
    let mut values = Vec::new();
    for (index, piece) in pieces.iter().enumerate().skip(1) {
        let last = index == pieces.len() - 1;
        let position = if last {
            if !rest.ends_with(piece) {
                return None;
            }
            rest.len() - piece.len()
        } else if piece.is_empty() {
            return None;
        } else {
            rest.find(piece)?
        };
        values.push(rest[..position].to_string());
        rest = &rest[position + piece.len()..];
    }
    Some(values)
}

/// Date and time of a Unix timestamp, in the current language.
pub fn format_time(secs: i64) -> String {
    format_time_in(lang(), secs)
}

/// Date and time of a Unix timestamp in the given language.
pub fn format_time_in(lang: Lang, secs: i64) -> String {
    let (year, month, day, hour, minute) = crate::util::civil_time(secs);
    match lang {
        Lang::De => format!("{day:02}.{month:02}.{year}, {hour:02}:{minute:02} UTC"),
        Lang::En => format!("{day} {} {year}, {hour:02}:{minute:02} UTC", month_short(month)),
    }
}

/// Date of a Unix timestamp, in the current language.
pub fn format_date(secs: i64) -> String {
    format_date_in(lang(), secs)
}

/// Date of a Unix timestamp in the given language.
pub fn format_date_in(lang: Lang, secs: i64) -> String {
    let (year, month, day, _, _) = crate::util::civil_time(secs);
    match lang {
        Lang::De => format!("{day:02}.{month:02}.{year}"),
        Lang::En => format!("{day} {} {year}", month_short(month)),
    }
}

fn month_short(month: u32) -> &'static str {
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(month.clamp(1, 12) - 1) as usize]
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn accept_language() {
        assert_eq!(Lang::from_accept_language("en-US,en;q=0.9,de;q=0.8"), Some(Lang::En));
        assert_eq!(Lang::from_accept_language("fr-FR, de;q=0.7, en;q=0.5"), Some(Lang::De));
        assert_eq!(Lang::from_accept_language("fr, es"), None);
        assert_eq!(Lang::from_accept_language(""), None);
    }

    #[test]
    fn standard_column_names() {
        assert_eq!(column_name_in(Lang::En, "todo", "Bereit"), "Ready");
        assert_eq!(column_name_in(Lang::De, "todo", "Ready"), "Bereit");
        assert_eq!(column_name_in(Lang::En, "todo", "Sprint"), "Sprint");
        assert_eq!(column_name_in(Lang::En, "custom", "Erledigt"), "Erledigt");
    }

    #[test]
    fn placeholders_and_messages() {
        assert_eq!(fill("{0} von {1}", &[&3, &"vier"]), "3 von vier");
        assert_eq!(
            match_pattern("Die Karte `{}` existiert nicht.", "Die Karte `W-001` existiert nicht."),
            Some(vec!["W-001".into()])
        );
        assert_eq!(match_pattern("Die Karte `{}` existiert nicht.", "Etwas anderes."), None);
        assert_eq!(translate_message(Lang::En, "Die Karte `W-001` existiert nicht."), "The card `W-001` does not exist.");
        assert_eq!(translate_message(Lang::De, "Die Karte `W-001` existiert nicht."), "Die Karte `W-001` existiert nicht.");
        assert_eq!(translate_message(Lang::En, "Völlig unbekannt."), "Völlig unbekannt.");
    }

    /// All `t("…")` and `tf("…")` texts of the interface, read from the source.
    fn wrapped_texts() -> BTreeSet<String> {
        let sources = [
            include_str!("lib.rs"),
            include_str!("api.rs"),
            include_str!("components.rs"),
            include_str!("util.rs"),
            include_str!("prefs.rs"),
            include_str!("pages/account.rs"),
            include_str!("pages/admin.rs"),
            include_str!("pages/board.rs"),
            include_str!("pages/card.rs"),
            include_str!("pages/drafts.rs"),
            include_str!("pages/login.rs"),
            include_str!("pages/project.rs"),
            include_str!("pages/projects.rs"),
            include_str!("pages/users.rs"),
        ];
        let mut texts = BTreeSet::new();
        for source in sources {
            for marker in ["t(", "tf(", "translate(lang, ", "translate(l, "] {
                let mut rest = source;
                while let Some(start) = rest.find(marker) {
                    // Skip identifiers that merely end in `t` (e.g. `alert(`).
                    let before = rest[..start].chars().last();
                    rest = &rest[start + marker.len()..];
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    // The text may start on the next line.
                    let Some(literal) = rest.trim_start().strip_prefix('"') else {
                        continue;
                    };
                    rest = literal;
                    let mut text = String::new();
                    let mut chars = rest.chars();
                    while let Some(c) = chars.next() {
                        match c {
                            '\\' => match chars.next() {
                                Some('n') => text.push('\n'),
                                Some(other) => text.push(other),
                                None => break,
                            },
                            '"' => break,
                            other => text.push(other),
                        }
                    }
                    texts.insert(text);
                }
            }
        }
        texts
    }

    #[test]
    fn every_text_is_translated() {
        let used = wrapped_texts();
        let table: BTreeSet<String> = en::TEXTS.iter().map(|(de, _)| de.to_string()).collect();
        let missing: Vec<_> = used.difference(&table).collect();
        assert!(missing.is_empty(), "Englische Übersetzung fehlt für: {missing:#?}");
        let unused: Vec<_> = table.difference(&used).collect();
        assert!(unused.is_empty(), "Übersetzung ohne Verwendung: {unused:#?}");
        let duplicates = en::TEXTS.len() - table.len();
        assert_eq!(duplicates, 0, "doppelte Einträge in en::TEXTS");
    }

    /// Error messages of the server crates: strings passed to `#[error(…)]`,
    /// `Invalid(…)`, `NotFound(…)`, `Err(…)`, `fail(…)` and `json_error(…)`.
    fn server_messages() -> BTreeSet<String> {
        let sources = [
            include_str!("../../core/src/board.rs"),
            include_str!("../../core/src/card.rs"),
            include_str!("../../core/src/merge.rs"),
            include_str!("../../store/src/auth.rs"),
            include_str!("../../store/src/db.rs"),
            include_str!("../../store/src/git.rs"),
            include_str!("../../store/src/lib.rs"),
            include_str!("../../store/src/ops.rs"),
            include_str!("../../store/src/snapshot.rs"),
            include_str!("../../server/src/rest.rs"),
            include_str!("../../server/src/web.rs"),
        ];
        let mut messages = BTreeSet::new();
        for source in sources {
            // Unit tests at the end of a file hold sample data, not messages.
            let source = source.split("#[cfg(test)]").next().unwrap_or(source);
            for marker in ["#[error(", "Invalid(", "NotFound(", "Err(", "fail(", "json_error("] {
                let mut rest = source;
                while let Some(start) = rest.find(marker) {
                    rest = &rest[start + marker.len()..];
                    let mut literal = rest.trim_start();
                    if marker == "json_error(" {
                        let Some((_, after)) = literal.split_once(',') else { continue };
                        literal = after.trim_start();
                    }
                    let literal = literal.strip_prefix("format!(").map_or(literal, str::trim_start);
                    let Some(literal) = literal.strip_prefix('"') else { continue };
                    let text: String = literal.split('"').next().unwrap_or_default().to_string();
                    // Pure pass-through like "{0}" carries no text of its own.
                    if text.contains(' ') && text.chars().any(char::is_alphabetic) {
                        messages.insert(text);
                    }
                }
            }
        }
        messages
    }

    /// Replaces `{name}` / `{0}` placeholders with a sample value.
    fn sample(message: &str) -> String {
        let mut out = String::new();
        let mut rest = message;
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            match rest[open..].find('}') {
                Some(close) => {
                    out.push_str("WERT");
                    rest = &rest[open + close + 1..];
                }
                None => {
                    rest = &rest[open..];
                    break;
                }
            }
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn every_server_message_is_translated() {
        let messages = server_messages();
        assert!(messages.len() > 40, "zu wenige Meldungen gefunden: {}", messages.len());
        let missing: Vec<_> = messages
            .iter()
            .filter(|message| {
                let example = sample(message);
                translate_message(Lang::En, &example) == example
            })
            .collect();
        assert!(missing.is_empty(), "Englisches Muster fehlt für: {missing:#?}");
    }

    #[test]
    fn placeholders_match_between_languages() {
        for (de, en) in en::TEXTS {
            for index in 0..5 {
                let marker = format!("{{{index}}}");
                assert_eq!(de.contains(&marker), en.contains(&marker), "Platzhalter {marker} in „{de}“ / „{en}“");
            }
        }
        for (de, en) in en::MESSAGES {
            assert_eq!(de.matches("{}").count(), en.matches("{}").count(), "Platzhalter in „{de}“ / „{en}“");
        }
    }
}
