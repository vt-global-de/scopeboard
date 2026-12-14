use leptos::prelude::*;

use crate::icons::{Icon, IconName};
use leptos_meta::Title;
use leptos_router::hooks::use_query_map;

/// Login form. It posts to the server route `/anmelden`, which sets the
/// session cookie and redirects; a full page load follows.
#[component]
pub fn LoginPage() -> impl IntoView {
    let query = use_query_map();
    let error = move || query.read().get("fehler");
    let next = move || query.read().get("weiter").unwrap_or_else(|| "/".into());
    view! {
        <Title text="Anmelden" />
        <main class="login">
            <form method="post" action="/anmelden" class="card login-box">
                <h1>
                    <span class="logo"><Icon name=IconName::Projects /></span>
                    " Scopeboard"
                </h1>
                <p class="muted">"Versionierte Projektpläne für dich und deine KI"</p>
                {move || error().map(|e| view! { <div class="notice error">{e}</div> })}
                <input type="hidden" name="weiter" value=next />
                <label>
                    "Benutzername"
                    <input type="text" name="username" autocomplete="username" required autofocus />
                </label>
                <label>
                    "Passwort"
                    <input type="password" name="password" autocomplete="current-password" required />
                </label>
                <button type="submit" class="primary">"Anmelden"</button>
            </form>
            <p class="login-version">{format!("Scopeboard v{}", crate::VERSION)}</p>
        </main>
    }
}

/// First-run setup: shown while no account exists. Posts to the server route
/// `/einrichten`, which creates the first admin account and signs it in.
#[component]
pub fn SetupPage() -> impl IntoView {
    let query = use_query_map();
    let error = move || query.read().get("fehler");
    view! {
        <Title text="Einrichten" />
        <main class="login">
            <form method="post" action="/einrichten" class="card login-box">
                <h1>
                    <span class="logo"><Icon name=IconName::Projects /></span>
                    " Scopeboard einrichten"
                </h1>
                <p class="muted">
                    "Es gibt noch kein Konto. Lege das erste Admin-Konto an; weitere Konten verwaltest du danach unter Konten."
                </p>
                {move || error().map(|e| view! { <div class="notice error">{e}</div> })}
                <label>
                    "Einrichtungscode"
                    <input type="text" name="code" autocomplete="off" spellcheck="false" placeholder="XXXX-XXXX-XXXX" required autofocus />
                    <span class="small muted">
                        "Steht beim Start im Container-Log, z. B. "
                        <code>"docker logs <container> 2>&1 | grep setup_code"</code>
                    </span>
                </label>
                <label>
                    "Benutzername"
                    <input type="text" name="username" autocomplete="username" required minlength="2" maxlength="64" />
                </label>
                <label>
                    "Anzeigename (optional)"
                    <input type="text" name="display_name" autocomplete="name" />
                </label>
                <label>
                    "Passwort"
                    <input type="password" name="password" autocomplete="new-password" required minlength="10" />
                </label>
                <label>
                    "Passwort wiederholen"
                    <input type="password" name="password_repeat" autocomplete="new-password" required minlength="10" />
                </label>
                <button type="submit" class="primary">"Admin-Konto anlegen"</button>
            </form>
            <p class="login-version">{format!("Scopeboard v{}", crate::VERSION)}</p>
        </main>
    }
}
