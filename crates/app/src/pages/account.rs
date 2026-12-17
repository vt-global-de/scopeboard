use leptos::prelude::*;

use crate::i18n::t;
use leptos_meta::Title;

use crate::api::{
    change_password, create_api_token, delete_api_token, end_own_sessions, error_text, list_api_tokens, list_own_sessions,
};
use crate::components::{ErrorBox, Loading, NoticeBar, SessionTable, use_confirm};
use crate::util::{Notice, format_time};

#[component]
pub fn AccountPage() -> impl IntoView {
    let session_version = RwSignal::new(0u32);
    view! {
        <Title text=t("Konto") />
        <div class="page-head">
            <h1>{t("Konto")}</h1>
        </div>
        <PasswordForm session_version />
        <Sessions version=session_version />
        <ApiTokens />
    }
}

/// Own browser sessions; others can be ended here, e.g. a forgotten device.
#[component]
fn Sessions(version: RwSignal<u32>) -> impl IntoView {
    let sessions = Resource::new(move || version.get(), |_| list_own_sessions());
    let notice = RwSignal::new(None::<Notice>);
    let dialog = use_confirm();
    let end = Action::new(move |id: &Option<i64>| {
        let id = *id;
        async move { end_own_sessions(id).await }
    });
    Effect::new(move |_| match end.value().get() {
        Some(Ok(())) => {
            notice.set(Some(Notice::Ok(t("Sitzung beendet.").into())));
            version.update(|v| *v += 1);
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    let on_end = Callback::new(move |id: i64| {
        dialog.ask(t("Diese Sitzung beenden? Das Gerät wird abgemeldet."), t("Beenden"), move || {
            end.dispatch(Some(id));
        });
    });

    view! {
        <section class="card">
            <div class="section-head">
                <h2>{t("Sitzungen")}</h2>
                <button
                    class="small"
                    on:click=move |_| {
                        dialog.ask(t("Alle anderen Sitzungen beenden?"), t("Beenden"), move || {
                            end.dispatch(None);
                        });
                    }
                >
                    {t("Alle anderen beenden")}
                </button>
            </div>
            <p class="muted">{t("Geräte und Browser, in denen dein Konto gerade angemeldet ist.")}</p>
            <NoticeBar notice />
            <Transition fallback=|| view! { <Loading /> }>
                {move || Suspend::new(async move {
                    match sessions.await {
                        Ok(list) => view! { <SessionTable sessions=list on_end /> }.into_any(),
                        Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                    }
                })}
            </Transition>
        </section>
    }
}

#[component]
fn PasswordForm(session_version: RwSignal<u32>) -> impl IntoView {
    let current = RwSignal::new(String::new());
    let new = RwSignal::new(String::new());
    let repeat = RwSignal::new(String::new());
    let notice = RwSignal::new(None::<Notice>);
    let save = Action::new(move |_: &()| {
        let (c, n) = (current.get_untracked(), new.get_untracked());
        async move { change_password(c, n).await }
    });
    Effect::new(move |_| match save.value().get() {
        Some(Ok(())) => {
            current.set(String::new());
            new.set(String::new());
            repeat.set(String::new());
            session_version.update(|v| *v += 1);
            notice.set(Some(Notice::Ok(t("Passwort geändert. Andere Sitzungen wurden beendet.").into())));
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    view! {
        <form
            class="card form-grid"
            on:submit=move |ev| {
                ev.prevent_default();
                if new.get_untracked() != repeat.get_untracked() {
                    notice.set(Some(Notice::Error(t("Die neuen Passwörter stimmen nicht überein.").into())));
                } else {
                    save.dispatch(());
                }
            }
        >
            <h2 class="wide">{t("Passwort ändern")}</h2>
            <div class="wide"><NoticeBar notice /></div>
            <label class="wide">{t("Aktuelles Passwort")} <input type="password" autocomplete="current-password" bind:value=current required /></label>
            <label>{t("Neues Passwort")} <input type="password" autocomplete="new-password" minlength="10" bind:value=new required /></label>
            <label>{t("Wiederholen")} <input type="password" autocomplete="new-password" minlength="10" bind:value=repeat required /></label>
            <div class="actions wide">
                <button type="submit" class="primary" disabled=move || save.pending().get()>{t("Ändern")}</button>
            </div>
        </form>
    }
}

#[component]
fn ApiTokens() -> impl IntoView {
    let version = RwSignal::new(0u32);
    let tokens = Resource::new(move || version.get(), |_| list_api_tokens());
    let name = RwSignal::new(String::new());
    let created = RwSignal::new(None::<String>);
    let notice = RwSignal::new(None::<Notice>);

    let create = Action::new(move |_: &()| {
        let n = name.get_untracked();
        async move { create_api_token(n).await }
    });
    Effect::new(move |_| match create.value().get() {
        Some(Ok(token)) => {
            created.set(Some(token));
            name.set(String::new());
            notice.set(None);
            version.update(|v| *v += 1);
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    let dialog = use_confirm();
    let delete = Action::new(move |id: &i64| {
        let id = *id;
        async move { delete_api_token(id).await }
    });
    Effect::new(move |_| match delete.value().get() {
        Some(Ok(())) => version.update(|v| *v += 1),
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });

    view! {
        <section class="card">
            <h2>{t("API-Tokens")}</h2>
            <p class="muted">
                {t("Für VS Code, Skripte und KI-Werkzeuge. Ein Token hat die Rechte deines Kontos und wird als ")}
                <code>"Authorization: Bearer …"</code> {t(" gesendet.")}
            </p>
            <NoticeBar notice />
            {move || created.get().map(|token| view! {
                <div class="notice ok">
                    {t("Neuer Token – er wird nur jetzt angezeigt:")}
                    <pre class="token">{token}</pre>
                    <button class="link" on:click=move |_| created.set(None)>{t("Ausblenden")}</button>
                </div>
            })}
            <form
                class="inline-form"
                on:submit=move |ev| {
                    ev.prevent_default();
                    create.dispatch(());
                }
            >
                <input type="text" placeholder=t("Name, z. B. VS Code Laptop") bind:value=name required maxlength="100" />
                <button type="submit" class="primary" disabled=move || create.pending().get()>{t("Token erzeugen")}</button>
            </form>
            <Transition fallback=|| view! { <Loading /> }>
                {move || Suspend::new(async move {
                    match tokens.await {
                        Ok(list) if list.is_empty() => view! { <p class="muted">{t("Noch keine Tokens.")}</p> }.into_any(),
                        Ok(list) => view! {
                            <table class="table">
                                <thead><tr><th>{t("Name")}</th><th>{t("Beginn")}</th><th>{t("Erstellt")}</th><th>{t("Zuletzt benutzt")}</th><th></th></tr></thead>
                                <tbody>
                                    {list
                                        .into_iter()
                                        .map(|token| {
                                            let id = token.id;
                                            view! {
                                                <tr>
                                                    <td>{token.name.clone()}</td>
                                                    <td><code>{token.prefix.clone()} "…"</code></td>
                                                    <td>{format_time(token.created_at)}</td>
                                                    <td>{token.last_used_at.map(format_time).unwrap_or_else(|| t("nie").into())}</td>
                                                    <td>
                                                        <button
                                                            class="danger small"
                                                            on:click=move |_| {
                                                                dialog.ask(t("Diesen Token widerrufen?"), t("Widerrufen"), move || {
                                                                    delete.dispatch(id);
                                                                });
                                                            }
                                                        >
                                                            {t("Widerrufen")}
                                                        </button>
                                                    </td>
                                                </tr>
                                            }
                                        })
                                        .collect_view()}
                                </tbody>
                            </table>
                        }
                        .into_any(),
                        Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                    }
                })}
            </Transition>
        </section>
    }
}
