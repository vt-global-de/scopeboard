//! Building blocks used by several pages.

use leptos::prelude::*;

use crate::api::error_text;
use crate::util::Notice;

#[component]
pub fn Loading() -> impl IntoView {
    view! { <p class="muted loading">"Lädt …"</p> }
}

#[component]
pub fn ErrorBox(error: ServerFnError) -> impl IntoView {
    view! { <div class="notice error">{error_text(&error)}</div> }
}

/// Shows the last notice of a page; a click hides it.
#[component]
pub fn NoticeBar(notice: RwSignal<Option<Notice>>) -> impl IntoView {
    move || {
        notice.get().map(|n| {
            view! {
                <div class=n.class() role="status" on:click=move |_| notice.set(None)>
                    {n.text().to_string()}
                </div>
            }
        })
    }
}

/// Rendered Markdown. HTML in the source is escaped by the renderer.
#[component]
pub fn Markdown(#[prop(into)] source: String, #[prop(optional)] interactive: bool) -> impl IntoView {
    let html = scopeboard_core::markdown::render(&source, interactive);
    view! { <div class="markdown" inner_html=html></div> }
}

/// Asks the browser for confirmation; always true while rendering on the server.
pub fn confirm(message: &str) -> bool {
    #[cfg(feature = "hydrate")]
    {
        window().confirm_with_message(message).unwrap_or(false)
    }
    #[cfg(not(feature = "hydrate"))]
    {
        let _ = message;
        true
    }
}
