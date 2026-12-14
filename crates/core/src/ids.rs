//! Validation of project slugs, card ids, board keys and column ids.

/// A project slug: lowercase letters, digits and dashes, 1–63 characters,
/// starting with a letter or digit.
pub fn is_valid_slug(slug: &str) -> bool {
    let bytes = slug.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 63
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// A board key: uppercase letter followed by up to nine uppercase letters or digits.
pub fn is_valid_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 10
        && bytes[0].is_ascii_uppercase()
        && bytes.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// A column id, which is also the card status: lowercase letters, digits and
/// underscores, 1–32 characters, starting with a letter.
pub fn is_valid_column_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 32
        && bytes[0].is_ascii_lowercase()
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

/// Splits a card id `KEY-NUMBER` into its key and number.
pub fn parse_card_id(id: &str) -> Option<(&str, u32)> {
    let (key, number) = id.rsplit_once('-')?;
    if !is_valid_key(key) || number.is_empty() || number.len() > 9 {
        return None;
    }
    if !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((key, number.parse().ok()?))
}

/// A card id is `KEY-NUMBER`, for example `X-014`.
pub fn is_valid_card_id(id: &str) -> bool {
    parse_card_id(id).is_some()
}

/// Formats a card id with at least three digits.
pub fn format_card_id(key: &str, number: u32) -> String {
    format!("{key}-{number:03}")
}

/// Derives a slug proposal from a project name.
pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for ch in name.chars() {
        let mapped: Option<&str> = match ch {
            'ä' | 'Ä' => Some("ae"),
            'ö' | 'Ö' => Some("oe"),
            'ü' | 'Ü' => Some("ue"),
            'ß' => Some("ss"),
            _ => None,
        };
        if let Some(text) = mapped {
            slug.push_str(text);
            dash = false;
        } else if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !slug.is_empty() {
            slug.push('-');
            dash = true;
        }
        if slug.len() >= 63 {
            break;
        }
    }
    slug.truncate(63);
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

/// Derives a board key proposal from a project name.
pub fn key_from_name(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| slugify(w).to_ascii_uppercase())
        .filter(|w| !w.is_empty())
        .collect();
    // Version numbers and years ("Relaunch 2026", "Scopeboard 0.3") do not
    // make a good prefix; use them only if nothing else is left.
    let lettered: Vec<String> = words.iter().filter(|w| w.chars().any(|c| c.is_ascii_alphabetic())).cloned().collect();
    let words = if lettered.is_empty() { words } else { lettered };
    let mut key: String = if words.len() > 1 {
        words.iter().filter_map(|w| w.chars().next()).take(5).collect()
    } else {
        words.first().map(|w| w.chars().take(4).collect()).unwrap_or_default()
    };
    key.retain(|c| c.is_ascii_alphanumeric());
    if !key.starts_with(|c: char| c.is_ascii_uppercase()) {
        key.insert(0, 'P');
    }
    key.truncate(10);
    key
}

/// Makes a proposed key unique among `taken` by appending a number:
/// `WEB`, `WEB2`, `WEB3` … (within the ten-character limit).
pub fn unique_key(base: &str, taken: &[String]) -> String {
    let is_taken = |candidate: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(candidate));
    if !is_taken(base) {
        return base.to_string();
    }
    for n in 2u32.. {
        let suffix = n.to_string();
        let mut stem = base.to_string();
        stem.truncate(10 - suffix.len());
        let candidate = format!("{stem}{suffix}");
        if !is_taken(&candidate) {
            return candidate;
        }
    }
    unreachable!("the number range is unbounded")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert!(is_valid_slug("x"));
        assert!(is_valid_slug("gitlab-onboarding-2"));
        assert!(!is_valid_slug(""));
        assert!(!is_valid_slug("-x"));
        assert!(!is_valid_slug("X"));
        assert!(!is_valid_slug("a/b"));
        assert!(!is_valid_slug(".."));
    }

    #[test]
    fn card_ids() {
        assert_eq!(parse_card_id("X-014"), Some(("X", 14)));
        assert_eq!(parse_card_id("SB2-1"), Some(("SB2", 1)));
        assert_eq!(parse_card_id("x-014"), None);
        assert_eq!(parse_card_id("X-"), None);
        assert_eq!(parse_card_id("X-1a"), None);
        assert_eq!(parse_card_id("../X-1"), None);
        assert_eq!(format_card_id("X", 14), "X-014");
        assert_eq!(format_card_id("X", 1234), "X-1234");
    }

    #[test]
    fn columns() {
        assert!(is_valid_column_id("in_progress"));
        assert!(!is_valid_column_id("In Progress"));
        assert!(!is_valid_column_id("1st"));
    }

    #[test]
    fn slugify_names() {
        assert_eq!(slugify("GitLab Anbindung"), "gitlab-anbindung");
        assert_eq!(slugify("  Größe & Übersicht!  "), "groesse-uebersicht");
        assert_eq!(slugify("***"), "");
    }

    #[test]
    fn keys_from_names() {
        assert_eq!(key_from_name("Scopeboard"), "SCOP");
        assert_eq!(key_from_name("GitLab Onboarding Plan"), "GOP");
        assert_eq!(key_from_name("2026 Ziele"), "ZIEL");
        assert_eq!(key_from_name("Scopeboard 0.3"), "SCOP");
        assert_eq!(key_from_name("Sprint 0 Website"), "SW");
        assert_eq!(key_from_name("2026"), "P2026");
        assert!(is_valid_key(&key_from_name("2026")));
        assert_eq!(key_from_name(""), "P");
    }

    #[test]
    fn unique_keys() {
        let taken = vec!["WEB".to_string(), "web2".to_string(), "ABCDEFGHIJ".to_string()];
        assert_eq!(unique_key("APP", &taken), "APP");
        assert_eq!(unique_key("WEB", &taken), "WEB3");
        assert_eq!(unique_key("ABCDEFGHIJ", &taken), "ABCDEFGHI2");
        assert!(is_valid_key(&unique_key("ABCDEFGHIJ", &taken)));
    }
}
