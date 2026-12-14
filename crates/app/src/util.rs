//! Small helpers shared by the pages.

use scopeboard_core::model::{ChangeSource, WriteOutcome};

/// Formats a Unix time as `13.12.2026, 14:05 UTC`.
///
/// Server and browser must render the same text for hydration, so the time
/// is always shown in UTC.
pub fn format_time(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{day:02}.{month:02}.{year}, {:02}:{:02} UTC", rest / 3600, (rest % 3600) / 60)
}

pub fn format_date(secs: i64) -> String {
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    format!("{day:02}.{month:02}.{year}")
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
    source.map_or("Git", ChangeSource::label)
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
            Notice::Ok("Gespeichert und mit einer gleichzeitigen Änderung zusammengeführt.".into())
        }
        WriteOutcome::Saved { .. } => Notice::Ok("Gespeichert.".into()),
        WriteOutcome::Unchanged => Notice::Ok("Keine Änderung.".into()),
        WriteOutcome::Pending { reason, .. } => Notice::Warn(format!(
            "Das Repo ist gerade nicht erreichbar. Die Änderung liegt als Entwurf vor und wird erneut versucht. ({reason})"
        )),
        WriteOutcome::Conflict { conflicts, .. } => Notice::Warn(format!(
            "Jemand hat gleichzeitig dieselben Felder geändert ({}). Die Änderung liegt als Entwurf vor und kann unter „Entwürfe“ aufgelöst werden.",
            conflicts.iter().map(|c| c.label.as_str()).collect::<Vec<_>>().join(", ")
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
        assert_eq!(format_time(0), "01.01.1970, 00:00 UTC");
        // 2026-12-13 14:05:00 UTC
        assert_eq!(format_time(1_797_170_700), "13.12.2026, 14:05 UTC");
        assert_eq!(format_date(951_782_400), "29.02.2000");
    }

    #[test]
    fn labels() {
        assert_eq!(parse_labels(" a, b ,A,, c"), vec!["a", "b", "c"]);
    }
}
