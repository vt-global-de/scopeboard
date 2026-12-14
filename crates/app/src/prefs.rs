//! Display preferences kept in plain cookies (not secret): the server reads
//! them while rendering, so the page arrives in the right theme and layout
//! without flashing.

use leptos::prelude::*;

use crate::i18n::t;

pub const THEME_COOKIE: &str = "scopeboard_theme";
pub const NAV_COOKIE: &str = "scopeboard_nav";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
    System,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Light, Theme::Dark, Theme::System];

    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::System => "system",
        }
    }

    pub fn parse(value: &str) -> Theme {
        match value {
            "light" => Theme::Light,
            "dark" => Theme::Dark,
            _ => Theme::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::Light => t("Hell"),
            Theme::Dark => t("Dunkel"),
            Theme::System => t("System"),
        }
    }
}

/// Finds a cookie in a `Cookie` header value.
pub fn cookie_in(header: &str, name: &str) -> Option<String> {
    header.split(';').filter_map(|part| part.trim().split_once('=')).find(|(key, _)| *key == name).map(|(_, v)| v.to_string())
}

/// Reads a cookie of the current request (server) or of the document (browser).
pub fn read_cookie(name: &str) -> Option<String> {
    #[cfg(feature = "ssr")]
    {
        let parts = use_context::<http::request::Parts>()?;
        let header = parts.headers.get(http::header::COOKIE)?.to_str().ok()?;
        cookie_in(header, name)
    }
    #[cfg(all(feature = "hydrate", not(feature = "ssr")))]
    {
        use wasm_bindgen::JsCast;
        let document = document().dyn_into::<web_sys::HtmlDocument>().ok()?;
        cookie_in(&document.cookie().ok()?, name)
    }
    #[cfg(not(any(feature = "ssr", feature = "hydrate")))]
    {
        let _ = name;
        None
    }
}

/// Stores a preference for a year and mirrors it on the `<html>` element.
pub fn store(name: &str, attribute: &str, value: &str) {
    #[cfg(feature = "hydrate")]
    {
        use wasm_bindgen::JsCast;
        if let Ok(document) = document().dyn_into::<web_sys::HtmlDocument>() {
            let _ = document.set_cookie(&format!("{name}={value}; Path=/; Max-Age=31536000; SameSite=Lax"));
        }
        if let Some(root) = document().document_element() {
            let _ = root.set_attribute(attribute, value);
        }
    }
    #[cfg(not(feature = "hydrate"))]
    {
        let _ = (name, attribute, value);
    }
}

pub fn initial_theme() -> Theme {
    read_cookie(THEME_COOKIE).map(|v| Theme::parse(&v)).unwrap_or(Theme::System)
}

pub fn initial_nav_collapsed() -> bool {
    read_cookie(NAV_COOKIE).as_deref() == Some("collapsed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_and_themes() {
        let header = "scopeboard_session=abc; scopeboard_theme=dark;scopeboard_nav=collapsed";
        assert_eq!(cookie_in(header, THEME_COOKIE).as_deref(), Some("dark"));
        assert_eq!(cookie_in(header, NAV_COOKIE).as_deref(), Some("collapsed"));
        assert_eq!(cookie_in(header, "missing"), None);
        assert_eq!(Theme::parse("dark"), Theme::Dark);
        assert_eq!(Theme::parse("unsinn"), Theme::System);
        for theme in Theme::ALL {
            assert_eq!(Theme::parse(theme.as_str()), theme);
        }
    }
}
