//! A small, self-drawn icon set (24×24, stroked with `currentColor`).

use leptos::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconName {
    Projects,
    Drafts,
    Account,
    Users,
    Logout,
    Sun,
    Moon,
    System,
    Collapse,
    Menu,
    Close,
    Plus,
    Log,
    Server,
}

impl IconName {
    fn paths(self) -> &'static [&'static str] {
        match self {
            // Three columns of a board.
            IconName::Projects => &["M4 4h4v16H4z", "M10 4h4v10h-4z", "M16 4h4v7h-4z"],
            // Inbox tray.
            IconName::Drafts => &["M3 13l3-8h12l3 8", "M3 13v6h18v-6", "M3 13h5l1.5 2.5h5L16 13h5"],
            IconName::Account => &["M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8z", "M4 20c1.2-3.5 4.3-5 8-5s6.8 1.5 8 5"],
            IconName::Users => &[
                "M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7z",
                "M2.5 19.5c1-3 3.5-4.5 6.5-4.5s5.5 1.5 6.5 4.5",
                "M16 4.3a3.5 3.5 0 0 1 0 6.4",
                "M18 15.3c1.6.6 2.8 2 3.5 4.2",
            ],
            IconName::Logout => &["M15 4h3a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-3", "M10 16l-4-4 4-4", "M6 12h10"],
            IconName::Sun => &[
                "M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8z",
                "M12 2v2",
                "M12 20v2",
                "M4.9 4.9l1.4 1.4",
                "M17.7 17.7l1.4 1.4",
                "M2 12h2",
                "M20 12h2",
                "M4.9 19.1l1.4-1.4",
                "M17.7 6.3l1.4-1.4",
            ],
            IconName::Moon => &["M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"],
            IconName::System => &["M3 5h18v11H3z", "M8 20h8", "M12 16v4"],
            IconName::Collapse => &["M4 4h16v16H4z", "M9 4v16", "M15.5 10L13.5 12l2 2"],
            IconName::Menu => &["M4 6h16", "M4 12h16", "M4 18h16"],
            IconName::Close => &["M6 6l12 12", "M18 6L6 18"],
            IconName::Plus => &["M12 5v14", "M5 12h14"],
            // A list with time marks.
            IconName::Log => &["M4 6h2", "M9 6h11", "M4 12h2", "M9 12h11", "M4 18h2", "M9 18h7"],
            // Two stacked server units.
            IconName::Server => &["M4 4h16v7H4z", "M4 13h16v7H4z", "M8 7.5h.01", "M8 16.5h.01"],
        }
    }
}

/// An icon; decorative unless a `label` is given.
#[component]
pub fn Icon(name: IconName, #[prop(optional, into)] label: Option<String>) -> impl IntoView {
    let hidden = if label.is_some() { "false" } else { "true" };
    view! {
        <svg
            class="icon"
            viewBox="0 0 24 24"
            width="20"
            height="20"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden=hidden
            role=label.as_ref().map(|_| "img")
            aria-label=label
        >
            {name.paths().iter().map(|d| view! { <path d=*d /> }).collect_view()}
        </svg>
    }
}
