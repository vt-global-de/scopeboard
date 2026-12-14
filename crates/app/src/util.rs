//! Small helpers shared by the pages.

use scopeboard_core::model::{ChangeSource, Role, WriteOutcome};

use crate::i18n::{lang, t, tf, translate_message};

/// Formats a Unix time as `13.12.2026, 14:05 UTC`.
///
/// Server and browser must render the same text for hydration, so the time
/// is always shown in UTC.
pub use crate::i18n::{format_date, format_time};

/// Date and time (UTC) of a Unix timestamp: year, month, day, hour, minute.
pub fn civil_time(secs: i64) -> (i64, u32, u32, i64, i64) {
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    (year, month, day, rest / 3600, (rest % 3600) / 60)
}

/// Days since 1970-01-01 to a proleptic Gregorian date (H. Hinnant).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

pub fn source_label(source: Option<ChangeSource>) -> &'static str {
    match source {
        None => "Git",
        Some(ChangeSource::Web) => "Dashboard",
        Some(ChangeSource::Api) => "API",
        Some(ChangeSource::Vscode) => "VS Code",
        Some(ChangeSource::Ai) => t("KI-Werkzeug"),
        Some(ChangeSource::Import) => "Import",
        Some(ChangeSource::System) => t("System"),
    }
}

pub fn role_label(role: Role) -> &'static str {
    match role {
        Role::Viewer => t("Lesen"),
        Role::Editor => t("Bearbeiten"),
        Role::Admin => t("Administration"),
    }
}

/// Splits a comma separated label input.
pub fn parse_labels(input: &str) -> Vec<String> {
    let mut labels: Vec<String> = Vec::new();
    for label in input.split(',').map(str::trim).filter(|l| !l.is_empty()) {
        if !labels.iter().any(|l| l.eq_ignore_ascii_case(label)) {
            labels.push(label.to_string());
        }
    }
    labels
}

/// What the interface reports after a write.
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    Ok(String),
    Warn(String),
    Error(String),
}

impl Notice {
    pub fn class(&self) -> &'static str {
        match self {
            Notice::Ok(_) => "notice ok",
            Notice::Warn(_) => "notice warn",
            Notice::Error(_) => "notice error",
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Notice::Ok(t) | Notice::Warn(t) | Notice::Error(t) => t,
        }
    }
}

pub fn outcome_notice(outcome: &WriteOutcome) -> Notice {
    match outcome {
        WriteOutcome::Saved { merged: true, .. } => {
            Notice::Ok(t("Gespeichert und mit einer gleichzeitigen Änderung zusammengeführt.").into())
        }
        WriteOutcome::Saved { .. } => Notice::Ok(t("Gespeichert.").into()),
        WriteOutcome::Unchanged => Notice::Ok(t("Keine Änderung.").into()),
        WriteOutcome::Pending { reason, .. } => Notice::Warn(tf(
            "Das Repo ist gerade nicht erreichbar. Die Änderung liegt als Entwurf vor und wird erneut versucht. ({0})",
            &[&translate_message(lang(), reason)],
        )),
        WriteOutcome::Conflict { conflicts, .. } => Notice::Warn(tf(
            "Jemand hat gleichzeitig dieselben Felder geändert ({0}). Die Änderung liegt als Entwurf vor und kann unter „Entwürfe“ aufgelöst werden.",
            &[&conflicts.iter().map(|c| translate_message(lang(), &c.label)).collect::<Vec<_>>().join(", ")],
        )),
    }
}

pub fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// Up to two initials for an avatar.
pub fn initials(name: &str) -> String {
    let mut letters = name.split_whitespace().filter_map(|word| word.chars().next()).flat_map(char::to_uppercase);
    let first = letters.next();
    let last = letters.last();
    match (first, last) {
        (Some(a), Some(b)) => format!("{a}{b}"),
        (Some(a), None) => a.to_string(),
        _ => "?".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_initials() {
        assert_eq!(initials("Erste Admin"), "EA");
        assert_eq!(initials("anna maria berg"), "AB");
        assert_eq!(initials("admin"), "A");
        assert_eq!(initials("  "), "?");
    }

    #[test]
    fn formats_times() {
        use crate::i18n::{Lang, format_date_in, format_time_in};
        assert_eq!(format_time_in(Lang::De, 0), "01.01.1970, 00:00 UTC");
        // 2026-12-13 14:05:00 UTC
        assert_eq!(format_time_in(Lang::De, 1_797_170_700), "13.12.2026, 14:05 UTC");
        assert_eq!(format_date_in(Lang::De, 951_782_400), "29.02.2000");
        assert_eq!(format_time_in(Lang::En, 1_797_170_700), "13 Dec 2026, 14:05 UTC");
        assert_eq!(format_date_in(Lang::En, 951_782_400), "29 Feb 2000");
    }

    #[test]
    fn labels() {
        assert_eq!(parse_labels(" a, b ,A,, c"), vec!["a", "b", "c"]);
    }
}
