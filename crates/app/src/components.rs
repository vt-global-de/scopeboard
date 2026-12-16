//! Building blocks used by several pages.

use leptos::prelude::*;

use crate::i18n::t;

use crate::api::error_text;
use crate::icons::{Icon, IconName};
use crate::util::Notice;

#[component]
pub fn Loading() -> impl IntoView {
    view! { <p class="muted loading">{t("Lädt …")}</p> }
}

#[component]
pub fn ErrorBox(error: ServerFnError) -> impl IntoView {
    view! { <div class="notice error">{error_text(&error)}</div> }
}

/// Shows the last notice of a page as a toast. Confirmations disappear
/// after a few seconds; warnings and errors stay until closed.
#[component]
pub fn NoticeBar(notice: RwSignal<Option<Notice>>) -> impl IntoView {
    Effect::new(move |_| {
        let Some(Notice::Ok(text)) = notice.get() else { return };
        #[cfg(feature = "hydrate")]
        set_timeout(
            move || {
                if matches!(notice.get_untracked(), Some(Notice::Ok(ref current)) if *current == text) {
                    notice.set(None);
                }
            },
            std::time::Duration::from_millis(4500),
        );
        #[cfg(not(feature = "hydrate"))]
        let _ = text;
    });
    move || {
        notice.get().map(|n| {
            let role = if matches!(n, Notice::Error(_)) { "alert" } else { "status" };
            view! {
                <div class=format!("toast {}", n.class()) role=role>
                    <span class="toast-text">{n.text().to_string()}</span>
                    <button class="icon-button toast-close" title=t("Schließen") on:click=move |_| notice.set(None)>
                        <Icon name=IconName::Close label=t("Schließen") />
                    </button>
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

/// A pending question of the confirmation dialog.
#[derive(Clone)]
struct Question {
    message: String,
    confirm_label: String,
    action: Callback<()>,
}

/// Confirmation dialog of the application, provided by the layout. Replaces
/// the browser's `confirm`, which cannot be styled and blocks the page.
#[derive(Clone, Copy)]
pub struct ConfirmDialog(RwSignal<Option<Question>>);

impl ConfirmDialog {
    pub fn provide() -> Self {
        let dialog = ConfirmDialog(RwSignal::new(None));
        provide_context(dialog);
        dialog
    }

    /// Asks before a destructive action; `action` runs only on confirmation.
    pub fn ask(self, message: impl Into<String>, confirm_label: impl Into<String>, action: impl Fn() + Send + Sync + 'static) {
        self.0.set(Some(Question {
            message: message.into(),
            confirm_label: confirm_label.into(),
            action: Callback::new(move |()| action()),
        }));
    }
}

pub fn use_confirm() -> ConfirmDialog {
    expect_context::<ConfirmDialog>()
}

/// Renders the dialog of [`ConfirmDialog`] while a question is open.
#[component]
pub fn ConfirmHost(dialog: ConfirmDialog) -> impl IntoView {
    let confirm_button = NodeRef::<leptos::html::Button>::new();
    Effect::new(move |_| {
        if dialog.0.with(Option::is_some)
            && let Some(button) = confirm_button.get()
        {
            let _ = button.focus();
        }
    });
    let close = move || dialog.0.set(None);
    view! {
        <Show when=move || dialog.0.with(Option::is_some)>
            <div class="dialog-backdrop" on:click=move |_| close()>
                <div
                    class="dialog"
                    role="alertdialog"
                    aria-modal="true"
                    aria-labelledby="dialog-message"
                    on:click=|ev| ev.stop_propagation()
                    on:keydown=move |ev| {
                        if ev.key() == "Escape" {
                            close();
                        }
                    }
                >
                    <p id="dialog-message">{move || dialog.0.with(|q| q.as_ref().map(|q| q.message.clone()))}</p>
                    <div class="dialog-actions">
                        <button on:click=move |_| close()>{t("Abbrechen")}</button>
                        <button
                            class="danger-solid"
                            node_ref=confirm_button
                            on:click=move |_| {
                                if let Some(question) = dialog.0.get_untracked() {
                                    dialog.0.set(None);
                                    question.action.run(());
                                }
                            }
                        >
                            {move || dialog.0.with(|q| q.as_ref().map(|q| q.confirm_label.clone()))}
                        </button>
                    </div>
                </div>
            </div>
        </Show>
    }
}

/// Browser sessions of an account. `on_end` ends one; the session of the
/// viewer is marked instead and ends by signing out.
#[component]
pub fn SessionTable(sessions: Vec<scopeboard_core::model::SessionInfo>, on_end: Callback<i64>) -> impl IntoView {
    use crate::util::{describe_agent, format_time};
    if sessions.is_empty() {
        return view! { <p class="muted">{t("Keine aktiven Sitzungen.")}</p> }.into_any();
    }
    view! {
        <table class="table sessions">
            <thead>
                <tr>
                    <th>{t("Browser")}</th>
                    <th>{t("Adresse")}</th>
                    <th>{t("Angemeldet")}</th>
                    <th>{t("Zuletzt aktiv")}</th>
                    <th>{t("Läuft ab")}</th>
                    <th></th>
                </tr>
            </thead>
            <tbody>
                {sessions
                    .into_iter()
                    .map(|session| {
                        let id = session.id;
                        view! {
                            <tr>
                                <td title=session.user_agent.clone()>{describe_agent(&session.user_agent)}</td>
                                <td><code>{session.client.clone()}</code></td>
                                <td class="small">{format_time(session.created_at)}</td>
                                <td class="small">{format_time(session.last_seen_at)}</td>
                                <td class="small">{format_time(session.expires_at)}</td>
                                <td>
                                    {if session.current {
                                        view! { <span class="badge ok">{t("Diese Sitzung")}</span> }.into_any()
                                    } else {
                                        view! {
                                            <button class="small danger" on:click=move |_| on_end.run(id)>{t("Beenden")}</button>
                                        }
                                            .into_any()
                                    }}
                                </td>
                            </tr>
                        }
                    })
                    .collect_view()}
            </tbody>
        </table>
    }
    .into_any()
}
