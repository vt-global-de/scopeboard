use leptos::prelude::*;
use leptos_meta::Title;
use scopeboard_core::model::{AccountSummary, Role};

use crate::api::{create_user, delete_user, error_text, list_users, reset_user_password, update_user};
use crate::components::{ErrorBox, Loading, NoticeBar, use_confirm};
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
            <Title text="Konten" />
            <div class="page-head">
                <div>
                    <span class="eyebrow">"Administration"</span>
                    <h1>"Konten"</h1>
                </div>
            </div>
            <NoticeBar notice />
            <NewUserForm notice on_created=reload />
            <Transition fallback=|| view! { <Loading /> }>
                {move || Suspend::new(async move {
                    match users.await {
                        Ok(list) => view! {
                            <table class="table users">
                                <thead>
                                    <tr><th>"Konto"</th><th>"Anzeigename"</th><th>"E-Mail"</th><th>"Rolle"</th><th>"Gesperrt"</th><th>"Letzte Anmeldung"</th><th></th></tr>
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
                .map(|r| view! { <option value=r.as_str() selected=move || role.get() == *r>{r.label()}</option> })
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
            notice.set(Some(Notice::Ok(format!("Konto `{}` angelegt.", username.get_untracked()))));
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
            <h2 class="wide">"Neues Konto"</h2>
            <label>"Benutzername" <input type="text" bind:value=username required autocomplete="off" /></label>
            <label>"Anzeigename" <input type="text" bind:value=display_name /></label>
            <label>"E-Mail (für Commits)" <input type="email" bind:value=email /></label>
            <label>"Rolle" {role_select(role)}</label>
            <label>"Startpasswort" <input type="password" bind:value=password required minlength="10" autocomplete="new-password" /></label>
            <div class="actions wide">
                <button type="submit" class="primary" disabled=move || create.pending().get()>"Anlegen"</button>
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

    let save = Action::new(move |_: &()| {
        let args = (display_name.get_untracked(), email.get_untracked(), role.get_untracked(), disabled.get_untracked());
        async move { update_user(id, args.0, args.1, args.2, args.3).await }
    });
    Effect::new(move |_| match save.value().get() {
        Some(Ok(())) => {
            notice.set(Some(Notice::Ok(format!("Konto `{}` gespeichert.", username.get_value()))));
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
            notice.set(Some(Notice::Ok(format!("Passwort von `{}` gesetzt, Sitzungen beendet.", username.get_value()))))
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    let dialog = use_confirm();
    let delete = Action::new(move |_: &()| async move { delete_user(id).await });
    Effect::new(move |_| match delete.value().get() {
        Some(Ok(())) => {
            notice.set(Some(Notice::Ok(format!("Konto `{}` gelöscht.", username.get_value()))));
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
            <td class="small">{user.last_login_at.map(format_time).unwrap_or_else(|| "nie".into())}</td>
            <td class="row-actions">
                <button class="small" disabled=move || save.pending().get() on:click=move |_| { save.dispatch(()); }>"Speichern"</button>
                <button class="small" on:click=move |_| resetting.update(|open| *open = !*open)>"Passwort setzen"</button>
                <button
                    class="small danger"
                    on:click=move |_| {
                        dialog.ask(format!("Konto `{}` löschen?", username.get_value()), "Löschen", move || {
                            delete.dispatch(());
                        });
                    }
                >
                    "Löschen"
                </button>
            </td>
        </tr>
        <Show when=move || resetting.get()>
            <tr class="reset-row">
                <td colspan="7">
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
                            "Neues Passwort für " <b>{username.get_value()}</b>
                            <input type="password" autocomplete="new-password" minlength="10" required bind:value=new_password />
                        </label>
                        <label>
                            "Wiederholen"
                            <input type="password" autocomplete="new-password" minlength="10" required bind:value=repeat_password />
                        </label>
                        <button type="submit" class="small primary" disabled=move || reset.pending().get()>"Setzen"</button>
                        <button
                            type="button"
                            class="small"
                            on:click=move |_| {
                                new_password.set(String::new());
                                repeat_password.set(String::new());
                                resetting.set(false);
                            }
                        >
                            "Abbrechen"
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
        Err("Das Passwort braucht mindestens 10 Zeichen.")
    } else if password != repeat {
        Err("Die Passwörter stimmen nicht überein.")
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
