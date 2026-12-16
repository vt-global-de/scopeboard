//! Small helpers shared by the pages.

use scopeboard_core::model::{AccessEvent, ChangeSource, Role, WriteOutcome};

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

/// Name of an access log event in the interface language.
pub fn event_label(event: AccessEvent) -> &'static str {
    match event {
        AccessEvent::Login => t("Anmeldung"),
        AccessEvent::LoginFailed => t("Anmeldung fehlgeschlagen"),
        AccessEvent::LoginBlocked => t("Anmeldung gesperrt"),
        AccessEvent::Logout => t("Abmeldung"),
        AccessEvent::Setup => t("Ersteinrichtung"),
        AccessEvent::SetupFailed => t("Ersteinrichtung abgewiesen"),
        AccessEvent::AccountCreated => t("Konto angelegt"),
        AccessEvent::AccountLocked => t("Konto gesperrt"),
        AccessEvent::AccountUnlocked => t("Konto entsperrt"),
        AccessEvent::AccountDeleted => t("Konto gelöscht"),
        AccessEvent::RoleChanged => t("Rolle geändert"),
        AccessEvent::PasswordChanged => t("Passwort geändert"),
        AccessEvent::PasswordReset => t("Passwort gesetzt"),
        AccessEvent::SessionsEnded => t("Sitzungen beendet"),
        AccessEvent::TokenCreated => t("API-Token erzeugt"),
        AccessEvent::TokenDeleted => t("API-Token widerrufen"),
    }
}

/// Details of a log entry: reason codes and roles in the interface language,
/// everything else (token names, counts) as stored.
pub fn event_detail(event: AccessEvent, detail: &str) -> String {
    let role = |code: &str| Role::parse(code.trim()).map_or_else(|| code.trim().to_string(), |r| role_label(r).to_string());
    match (event, detail) {
        (_, "") => String::new(),
        (AccessEvent::LoginFailed, "unknown_account") => t("Konto unbekannt").into(),
        (AccessEvent::LoginFailed, "account_locked") => t("Konto gesperrt").into(),
        (AccessEvent::LoginFailed, "wrong_password") => t("Passwort falsch").into(),
        (AccessEvent::AccountCreated, code) => role(code),
        (AccessEvent::RoleChanged, change) => match change.split_once('→') {
            Some((from, to)) => format!("{} → {}", role(from), role(to)),
            None => change.to_string(),
        },
        (AccessEvent::SessionsEnded, count) => tf("Anzahl: {0}", &[&count]),
        (_, other) => other.to_string(),
    }
}

/// Browser and system of a `User-Agent`, e.g. `Firefox · Linux`.
pub fn describe_agent(agent: &str) -> String {
    if agent.trim().is_empty() {
        return t("unbekannt").into();
    }
    let browser = [
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
        ("curl/", "curl"),
    ]
    .into_iter()
    .find(|(marker, _)| agent.contains(marker))
    .map(|(_, name)| name);
    let system = [
        ("Android", "Android"),
        ("iPhone", "iOS"),
        ("iPad", "iPadOS"),
        ("Windows", "Windows"),
        ("Mac OS X", "macOS"),
        ("CrOS", "ChromeOS"),
        ("Linux", "Linux"),
    ]
    .into_iter()
    .find(|(marker, _)| agent.contains(marker))
    .map(|(_, name)| name);
    match (browser, system) {
        (Some(b), Some(s)) => format!("{b} · {s}"),
        (Some(name), None) | (None, Some(name)) => name.to_string(),
        (None, None) => agent.chars().take(40).collect(),
    }
}

/// A byte count in a readable unit, e.g. `12.5 MB`.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    let text = if unit == 0 { format!("{bytes} B") } else { format!("{value:.1} {}", UNITS[unit]) };
    match lang() {
        crate::i18n::Lang::De => text.replace('.', ","),
        crate::i18n::Lang::En => text,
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
    fn agents() {
        let firefox = "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0";
        assert_eq!(describe_agent(firefox), "Firefox · Linux");
        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0";
        assert_eq!(describe_agent(edge), "Edge · Windows");
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
        assert_eq!(describe_agent(iphone), "Safari · iOS");
        assert_eq!(describe_agent("curl/8.17.0"), "curl");
    }

    #[test]
    fn labels() {
        assert_eq!(parse_labels(" a, b ,A,, c"), vec!["a", "b", "c"]);
    }
}
