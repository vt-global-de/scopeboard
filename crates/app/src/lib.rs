//! Web interface of Scopeboard.
//!
//! The same components render on the server (`ssr`) and hydrate in the
//! browser (`hydrate`). Data flows exclusively through the server functions
//! in [`api`].

#![recursion_limit = "256"]

pub mod api;
mod components;
mod pages;
pub mod util;

use leptos::prelude::*;
use leptos_meta::{MetaTags, Stylesheet, Title, provide_meta_context};
use leptos_router::components::{A, Outlet, ParentRoute, Route, Router, Routes};
use leptos_router::path;
use scopeboard_core::model::UserInfo;

use crate::pages::*;

/// HTML document around the application, rendered on the server only.
pub fn shell(options: LeptosOptions) -> impl IntoView {
    view! {
        <!DOCTYPE html>
        <html lang="de">
            <head>
                <meta charset="utf-8" />
                <meta name="viewport" content="width=device-width, initial-scale=1" />
                <link rel="icon" type="image/svg+xml" href="/favicon.svg" />
                <HydrationScripts options />
                <MetaTags />
            </head>
            <body>
                <App />
            </body>
        </html>
    }
}

/// Counter that increases whenever the planning repository changes. Pages
/// read it to reload their data.
#[derive(Clone, Copy)]
pub struct Live(pub RwSignal<u64>);

impl Live {
    pub fn get(&self) -> u64 {
        self.0.get()
    }

    pub fn bump(&self) {
        self.0.update(|v| *v += 1);
    }
}

/// The signed-in account, loaded once per page load.
#[derive(Clone, Copy)]
pub struct Session(pub Resource<Option<UserInfo>>);

pub fn use_live() -> Live {
    expect_context::<Live>()
}

#[component]
pub fn App() -> impl IntoView {
    provide_meta_context();
    let live = Live(RwSignal::new(0));
    provide_context(live);
    let session = Session(Resource::new(|| (), |_| async { api::whoami().await.ok().flatten() }));
    provide_context(session);

    Effect::new(move |_| {
        #[cfg(feature = "hydrate")]
        connect_events(live);
    });

    view! {
        <Stylesheet id="leptos" href="/pkg/scopeboard.css" />
        <Title formatter=|text: String| if text.is_empty() { "Scopeboard".to_string() } else { format!("{text} · Scopeboard") } />
        <Router>
            <Routes fallback=|| view! { <NotFound /> }>
                <Route path=path!("/anmelden") view=LoginPage />
                <Route path=path!("/einrichten") view=SetupPage />
                <ParentRoute path=path!("") view=Layout>
                    <Route path=path!("/") view=ProjectsPage />
                    <Route path=path!("/entwuerfe") view=DraftsPage />
                    <Route path=path!("/konto") view=AccountPage />
                    <Route path=path!("/admin/konten") view=UsersPage />
                    <ParentRoute path=path!("/p/:slug") view=ProjectLayout>
                        <Route path=path!("") view=BoardPage />
                        <Route path=path!("/karte/:id") view=CardPage />
                        <Route path=path!("/scope") view=ScopePage />
                        <Route path=path!("/verlauf") view=HistoryPage />
                        <Route path=path!("/kontext") view=ContextPage />
                        <Route path=path!("/import") view=ImportPage />
                        <Route path=path!("/einstellungen") view=SettingsPage />
                    </ParentRoute>
                </ParentRoute>
            </Routes>
        </Router>
    }
}

/// Opens the change stream of the server. The browser reconnects by itself.
#[cfg(feature = "hydrate")]
fn connect_events(live: Live) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    let Ok(source) = web_sys::EventSource::new("/api/events") else {
        return;
    };
    let on_change = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |_event: web_sys::MessageEvent| live.bump());
    source.set_onmessage(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();
    // The connection lives as long as the page.
    std::mem::forget(source);
}

#[component]
fn Layout() -> impl IntoView {
    let session = expect_context::<Session>();
    view! {
        <header class="topbar">
            <A href="/" attr:class="brand">
                <span class="logo">"◧"</span>
                " Scopeboard"
            </A>
            <nav class="topnav">
                <A href="/">"Projekte"</A>
                <A href="/entwuerfe">"Entwürfe"</A>
                <Transition fallback=|| ()>
                    {move || Suspend::new(async move {
                        let user = session.0.await;
                        user.map(|user| {
                            let admin = user.role.is_admin();
                            view! {
                                {admin.then(|| view! { <A href="/admin/konten">"Konten"</A> })}
                                <A href="/konto" attr:class="user">
                                    {user.display_name.clone()}
                                    <span class="role">{user.role.label()}</span>
                                </A>
                                <form method="post" action="/abmelden" class="inline">
                                    <button type="submit" class="link">"Abmelden"</button>
                                </form>
                            }
                        })
                    })}
                </Transition>
            </nav>
        </header>
        <main class="page">
            <Outlet />
        </main>
    }
}

#[component]
fn NotFound() -> impl IntoView {
    #[cfg(feature = "ssr")]
    {
        if let Some(response) = use_context::<leptos_axum::ResponseOptions>() {
            response.set_status(http::StatusCode::NOT_FOUND);
        }
    }
    view! {
        <main class="page narrow">
            <Title text="Nicht gefunden" />
            <h1>"Nicht gefunden"</h1>
            <p>"Diese Seite gibt es nicht. " <a href="/">"Zur Übersicht"</a></p>
        </main>
    }
}

/// Whether the signed-in account may change content.
pub fn can_edit() -> Signal<bool> {
    let session = expect_context::<Session>();
    Signal::derive(move || session.0.get().flatten().is_some_and(|u| u.role.can_edit()))
}
