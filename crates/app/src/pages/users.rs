use leptos::prelude::*;

use crate::i18n::{t, tf};
use leptos_meta::Title;
use scopeboard_core::model::{AccountSummary, Role};

use super::admin::AdminHead;
use crate::api::{
    create_user, delete_user, end_user_sessions, error_text, list_user_sessions, list_users, reset_user_password, update_user,
};
use crate::components::{ErrorBox, Loading, NoticeBar, SessionTable, use_confirm};
use crate::util::{Notice, format_time};

const ROLES: [Role; 3] = [Role::Viewer, Role::Editor, Role::Admin];

#[component]
pub fn UsersPage() -> impl IntoView {
    let version = RwSignal::new(0u32);
    let users = Resource::new(move || version.get(), |_| list_users());
    let notice = RwSignal::new(None::<Notice>);
    let reload = move || version.update(|v| *v += 1);

    view! {
        <div class="admin-area">
            <Title text=t("Konten") />
            <AdminHead title=t("Konten") />
            <NoticeBar notice />
            <NewUserForm notice on_created=reload />
            <Transition fallback=|| view! { <Loading /> }>
                {move || Suspend::new(async move {
                    match users.await {
                        Ok(list) => view! {
                            <table class="table users">
                                <thead>
                                    <tr><th>{t("Konto")}</th><th>{t("Anzeigename")}</th><th>{t("E-Mail")}</th><th>{t("Rolle")}</th><th>{t("Gesperrt")}</th><th>{t("Sitzungen")}</th><th>{t("Letzte Anmeldung")}</th><th></th></tr>
                                </thead>
                                <tbody>
                                    {list.into_iter().map(|u| view! { <UserRow user=u notice on_change=reload /> }).collect_view()}
                                </tbody>
                            </table>
                        }
                        .into_any(),
                        Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                    }
                })}
            </Transition>
        </div>
    }
}

fn role_select(role: RwSignal<Role>) -> impl IntoView {
    view! {
        <select on:change:target=move |ev| {
            if let Some(r) = Role::parse(&ev.target().value()) {
                role.set(r);
            }
        }>
            {ROLES
                .iter()
                .map(|r| view! { <option value=r.as_str() selected=move || role.get() == *r>{crate::util::role_label(*r)}</option> })
                .collect_view()}
        </select>
    }
}

#[component]
fn NewUserForm(notice: RwSignal<Option<Notice>>, on_created: impl Fn() + Copy + Send + Sync + 'static) -> impl IntoView {
    let username = RwSignal::new(String::new());
    let display_name = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let role = RwSignal::new(Role::Editor);
    let create = Action::new(move |_: &()| {
        let args = (
            username.get_untracked(),
            display_name.get_untracked(),
            email.get_untracked(),
            password.get_untracked(),
            role.get_untracked(),
        );
        async move { create_user(args.0, args.1, args.2, args.3, args.4).await }
    });
    Effect::new(move |_| match create.value().get() {
        Some(Ok(_)) => {
            notice.set(Some(Notice::Ok(tf("Konto `{0}` angelegt.", &[&username.get_untracked()]))));
            username.set(String::new());
            display_name.set(String::new());
            email.set(String::new());
            password.set(String::new());
            on_created();
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    view! {
        <form
            class="card form-grid"
            on:submit=move |ev| {
                ev.prevent_default();
                create.dispatch(());
            }
        >
            <h2 class="wide">{t("Neues Konto")}</h2>
            <label>{t("Benutzername")} <input type="text" bind:value=username required autocomplete="off" /></label>
            <label>{t("Anzeigename")} <input type="text" bind:value=display_name /></label>
            <label>{t("E-Mail (für Commits)")} <input type="email" bind:value=email /></label>
            <label>{t("Rolle")} {role_select(role)}</label>
            <label>{t("Startpasswort")} <input type="password" bind:value=password required minlength="10" autocomplete="new-password" /></label>
            <div class="actions wide">
                <button type="submit" class="primary" disabled=move || create.pending().get()>{t("Anlegen")}</button>
            </div>
        </form>
    }
}

#[component]
fn UserRow(
    user: AccountSummary,
    notice: RwSignal<Option<Notice>>,
    on_change: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let id = user.id;
    let display_name = RwSignal::new(user.display_name.clone());
    let email = RwSignal::new(user.email.clone());
    let role = RwSignal::new(user.role);
    let disabled = RwSignal::new(user.disabled);
    let username = StoredValue::new(user.username.clone());
    let session_count = RwSignal::new(user.active_sessions);
    let session_version = RwSignal::new(0u32);
    let sessions_open = RwSignal::new(false);

    let save = Action::new(move |_: &()| {
        let args = (display_name.get_untracked(), email.get_untracked(), role.get_untracked(), disabled.get_untracked());
        async move { update_user(id, args.0, args.1, args.2, args.3).await }
    });
    Effect::new(move |_| match save.value().get() {
        Some(Ok(())) => {
            notice.set(Some(Notice::Ok(tf("Konto `{0}` gespeichert.", &[&username.get_value()]))));
            on_change();
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    let resetting = RwSignal::new(false);
    let new_password = RwSignal::new(String::new());
    let repeat_password = RwSignal::new(String::new());
    let reset = Action::new(move |password: &String| {
        let password = password.clone();
        async move { reset_user_password(id, password).await }
    });
    Effect::new(move |_| match reset.value().get() {
        Some(Ok(())) => {
            new_password.set(String::new());
            repeat_password.set(String::new());
            resetting.set(false);
            session_count.set(0);
            session_version.update(|v| *v += 1);
            notice.set(Some(Notice::Ok(tf("Passwort von `{0}` gesetzt, Sitzungen beendet.", &[&username.get_value()]))))
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    let dialog = use_confirm();
    let delete = Action::new(move |_: &()| async move { delete_user(id).await });
    Effect::new(move |_| match delete.value().get() {
        Some(Ok(())) => {
            notice.set(Some(Notice::Ok(tf("Konto `{0}` gelöscht.", &[&username.get_value()]))));
            on_change();
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });

    view! {
        <tr>
            <td><b>{user.username.clone()}</b></td>
            <td><input type="text" bind:value=display_name /></td>
            <td><input type="email" bind:value=email /></td>
            <td>{role_select(role)}</td>
            <td><input type="checkbox" bind:checked=disabled /></td>
            <td>
                <button
                    class="link"
                    title=t("Sitzungen anzeigen")
                    aria-expanded=move || if sessions_open.get() { "true" } else { "false" }
                    on:click=move |_| sessions_open.update(|open| *open = !*open)
                >
                    {move || session_count.get()}
                </button>
            </td>
            <td class="small">{user.last_login_at.map(format_time).unwrap_or_else(|| t("nie").into())}</td>
            <td>
                <div class="row-actions">
                    <button class="small" disabled=move || save.pending().get() on:click=move |_| { save.dispatch(()); }>{t("Speichern")}</button>
                    <button class="small" on:click=move |_| resetting.update(|open| *open = !*open)>{t("Passwort setzen")}</button>
                    <button
                        class="small danger"
                        on:click=move |_| {
                            dialog.ask(tf("Konto `{0}` löschen?", &[&username.get_value()]), t("Löschen"), move || {
                                delete.dispatch(());
                            });
                        }
                    >
                        {t("Löschen")}
                    </button>
                </div>
            </td>
        </tr>
        <Show when=move || sessions_open.get()>
            <tr class="reset-row">
                <td colspan="8">
                    <UserSessions id username=username.get_value() count=session_count version=session_version notice />
                </td>
            </tr>
        </Show>
        <Show when=move || resetting.get()>
            <tr class="reset-row">
                <td colspan="8">
                    <form
                        class="inline-form"
                        on:submit=move |ev| {
                            ev.prevent_default();
                            match check_new_password(&new_password.get_untracked(), &repeat_password.get_untracked()) {
                                Ok(()) => {
                                    reset.dispatch(new_password.get_untracked());
                                }
                                Err(message) => notice.set(Some(Notice::Error(message.into()))),
                            }
                        }
                    >
                        <label>
                            {t("Neues Passwort für ")} <b>{username.get_value()}</b>
                            <input type="password" autocomplete="new-password" minlength="10" required bind:value=new_password />
                        </label>
                        <label>
                            {t("Wiederholen")}
                            <input type="password" autocomplete="new-password" minlength="10" required bind:value=repeat_password />
                        </label>
                        <button type="submit" class="small primary" disabled=move || reset.pending().get()>{t("Setzen")}</button>
                        <button
                            type="button"
                            class="small"
                            on:click=move |_| {
                                new_password.set(String::new());
                                repeat_password.set(String::new());
                                resetting.set(false);
                            }
                        >
                            {t("Abbrechen")}
                        </button>
                    </form>
                </td>
            </tr>
        </Show>
    }
}

/// Client-side pre-check; the server enforces the same minimum length.
fn check_new_password(password: &str, repeat: &str) -> Result<(), &'static str> {
    if password.chars().count() < 10 {
        Err(t("Das Passwort braucht mindestens 10 Zeichen."))
    } else if password != repeat {
        Err(t("Die Passwörter stimmen nicht überein."))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::check_new_password;

    #[test]
    fn new_password_checks() {
        assert!(check_new_password("kurz", "kurz").is_err());
        assert!(check_new_password("lang-genug-1", "lang-genug-2").is_err());
        assert!(check_new_password("lang-genug-1", "lang-genug-1").is_ok());
    }
}

/// Sessions of one account, opened from its row.
#[component]
fn UserSessions(
    id: i64,
    username: String,
    count: RwSignal<u32>,
    version: RwSignal<u32>,
    notice: RwSignal<Option<Notice>>,
) -> impl IntoView {
    let sessions = Resource::new(move || version.get(), move |_| list_user_sessions(id));
    let username = StoredValue::new(username);
    let dialog = use_confirm();
    let end = Action::new(move |session: &Option<i64>| {
        let session = *session;
        async move { end_user_sessions(id, session).await }
    });
    Effect::new(move |_| match end.value().get() {
        Some(Ok(())) => {
            notice.set(Some(Notice::Ok(tf("Sitzungen von `{0}` beendet.", &[&username.get_value()]))));
            version.update(|v| *v += 1);
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    let on_end = Callback::new(move |session: i64| {
        dialog.ask(t("Diese Sitzung beenden? Das Gerät wird abgemeldet."), t("Beenden"), move || {
            end.dispatch(Some(session));
        });
    });
    view! {
        <div class="sub-panel">
            <div class="section-head">
                <h3>{move || tf("Sitzungen von `{0}`", &[&username.get_value()])}</h3>
                <button
                    class="small danger"
                    on:click=move |_| {
                        dialog.ask(tf("Alle Sitzungen von `{0}` beenden?", &[&username.get_value()]), t("Beenden"), move || {
                            end.dispatch(None);
                        });
                    }
                >
                    {t("Alle beenden")}
                </button>
            </div>
            <Transition fallback=|| view! { <Loading /> }>
                {move || Suspend::new(async move {
                    match sessions.await {
                        Ok(list) => {
                            count.set(list.len() as u32);
                            view! { <SessionTable sessions=list on_end /> }.into_any()
                        }
                        Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                    }
                })}
            </Transition>
        </div>
    }
}
