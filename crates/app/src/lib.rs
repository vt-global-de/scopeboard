//! Web interface of Scopeboard.
//!
//! The same components render on the server (`ssr`) and hydrate in the
//! browser (`hydrate`). Data flows exclusively through the server functions
//! in [`api`].

#![recursion_limit = "256"]

pub mod api;
mod components;
pub mod i18n;
pub mod icons;
mod pages;
pub mod prefs;
pub mod util;

use leptos::prelude::*;
use leptos_meta::{MetaTags, Stylesheet, Title, provide_meta_context};
use leptos_router::components::{A, Outlet, ParentRoute, Route, Router, Routes};
use leptos_router::hooks::use_location;
use leptos_router::path;
use scopeboard_core::model::UserInfo;

use crate::components::{ConfirmDialog, ConfirmHost};
use crate::i18n::{Lang, t};
use crate::icons::{Icon, IconName};
use crate::pages::*;
use crate::prefs::{NAV_COOKIE, THEME_COOKIE, Theme};

/// Version of this build, shown in the interface.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// HTML document around the application, rendered on the server only.
pub fn shell(options: LeptosOptions) -> impl IntoView {
    let theme = prefs::initial_theme().as_str();
    let nav = if prefs::initial_nav_collapsed() { "collapsed" } else { "expanded" };
    let lang = i18n::resolve().code();
    view! {
        <!DOCTYPE html>
        <html lang=lang data-theme=theme data-nav=nav>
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
    provide_context(i18n::resolve());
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
                    <Route path=path!("/admin/protokoll") view=AccessLogPage />
                    <Route path=path!("/admin/system") view=SystemPage />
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
    let dialog = ConfirmDialog::provide();
    let collapsed = RwSignal::new(prefs::initial_nav_collapsed());
    // Off-canvas menu on small screens; closes on every navigation.
    let open = RwSignal::new(false);
    let location = use_location();
    Effect::new(move |_| {
        location.pathname.track();
        open.set(false);
    });
    let toggle_collapsed = move |_| {
        let next = !collapsed.get_untracked();
        collapsed.set(next);
        prefs::store(NAV_COOKIE, "data-nav", if next { "collapsed" } else { "expanded" });
    };

    view! {
        <div class="app" class:nav-open=move || open.get()>
            <aside class="sidebar" aria-label=t("Navigation")>
                <div class="sidebar-head">
                    <A href="/" attr:class="brand">
                        <span class="brand-mark" aria-hidden="true">
                            <Icon name=IconName::Projects />
                        </span>
                        <span class="brand-name">"Scopeboard"</span>
                    </A>
                    <button class="icon-button collapse" title=t("Seitenleiste ein- oder ausklappen") on:click=toggle_collapsed>
                        <Icon name=IconName::Collapse label=t("Seitenleiste ein- oder ausklappen") />
                    </button>
                    <button class="icon-button close-nav" title=t("Menü schließen") on:click=move |_| open.set(false)>
                        <Icon name=IconName::Close label=t("Menü schließen") />
                    </button>
                </div>
                <nav class="sidebar-nav">
                    <NavLink href="/" icon=IconName::Projects label=t("Projekte") exact=true />
                    <SidebarProjects />
                    <NavLink href="/entwuerfe" icon=IconName::Drafts label=t("Entwürfe") />
                    <AdminLinks />
                </nav>
                <div class="sidebar-foot">
                    <div class="switches">
                        <ThemeSwitch />
                        <LangSwitch />
                    </div>
                    <SidebarAccount />
                    <div class="version" title=format!("Scopeboard {VERSION}")>{format!("v{VERSION}")}</div>
                </div>
            </aside>
            <div class="scrim" on:click=move |_| open.set(false)></div>
            <div class="content">
                <header class="mobile-bar">
                    <button class="icon-button" title=t("Menü öffnen") on:click=move |_| open.set(true)>
                        <Icon name=IconName::Menu label=t("Menü öffnen") />
                    </button>
                    <A href="/" attr:class="brand">
                        <span class="brand-mark" aria-hidden="true">
                            <Icon name=IconName::Projects />
                        </span>
                        <span class="brand-name">"Scopeboard"</span>
                    </A>
                </header>
                <main class="page">
                    <Outlet />
                </main>
            </div>
            <ConfirmHost dialog />
        </div>
    }
}

/// A navigation entry; the label doubles as tooltip in the collapsed bar.
#[component]
fn NavLink(
    href: &'static str,
    icon: IconName,
    label: &'static str,
    #[prop(optional)] exact: bool,
    /// Administration entries use the second accent colour.
    #[prop(optional)]
    admin: bool,
) -> impl IntoView {
    let location = use_location();
    let active = move || {
        let path = location.pathname.get();
        if exact { path == href } else { path == href || path.starts_with(&format!("{href}/")) }
    };
    view! {
        <a href=href class="nav-link" class:admin=admin class:active=active aria-current=move || active().then_some("page") title=label>
            <Icon name=icon />
            <span class="nav-label">{label}</span>
        </a>
    }
}

/// Quick access to the projects, below the overview entry.
#[component]
fn SidebarProjects() -> impl IntoView {
    let live = use_live();
    let location = use_location();
    let projects = Resource::new(move || live.get(), |_| async { api::list_projects().await.unwrap_or_default() });
    view! {
        <Transition fallback=|| ()>
            {move || {
                projects
                    .get()
                    .filter(|list| !list.is_empty())
                    .map(|list| {
                        view! {
                            <ul class="nav-projects">
                                {list
                                    .into_iter()
                                    .map(|project| {
                                        let href = format!("/p/{}", project.slug);
                                        let prefix = format!("{href}/");
                                        let target = href.clone();
                                        let active = move || {
                                            let path = location.pathname.get();
                                            path == target || path.starts_with(&prefix)
                                        };
                                        view! {
                                            <li>
                                                <a
                                                    href=href
                                                    class="nav-project"
                                                    class:active=active
                                                    title=project.name.clone()
                                                >
                                                    <span class="project-key">{project.key.clone()}</span>
                                                    <span class="nav-label">{project.name.clone()}</span>
                                                </a>
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ul>
                        }
                    })
            }}
        </Transition>
    }
}

#[component]
fn AdminLinks() -> impl IntoView {
    let session = expect_context::<Session>();
    view! {
        <Transition fallback=|| ()>
            {move || {
                session
                    .0
                    .get()
                    .flatten()
                    .filter(|user| user.role.is_admin())
                    .map(|_| {
                        view! {
                            <div class="nav-section">{t("Administration")}</div>
                            <NavLink href="/admin/konten" icon=IconName::Users label=t("Konten") admin=true />
                            <NavLink href="/admin/protokoll" icon=IconName::Log label=t("Zugriffsprotokoll") admin=true />
                            <NavLink href="/admin/system" icon=IconName::Server label=t("System") admin=true />
                        }
                    })
            }}
        </Transition>
    }
}

/// Light, dark or following the operating system.
#[component]
fn ThemeSwitch() -> impl IntoView {
    let theme = RwSignal::new(prefs::initial_theme());
    view! {
        <div class="theme-switch" role="radiogroup" aria-label=t("Farbschema")>
            {Theme::ALL
                .into_iter()
                .map(|option| {
                    let icon = match option {
                        Theme::Light => IconName::Sun,
                        Theme::Dark => IconName::Moon,
                        Theme::System => IconName::System,
                    };
                    view! {
                        <button
                            role="radio"
                            title=option.label()
                            aria-checked=move || if theme.get() == option { "true" } else { "false" }
                            class:active=move || theme.get() == option
                            on:click=move |_| {
                                theme.set(option);
                                prefs::store(THEME_COOKIE, "data-theme", option.as_str());
                            }
                        >
                            <Icon name=icon label=option.label() />
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

/// German or English. Stores the choice (cookie and account) and reloads,
/// so that every text, including server messages, follows.
#[component]
pub(crate) fn LangSwitch() -> impl IntoView {
    let current = i18n::lang();
    let switch = Action::new(move |lang: &Lang| {
        let code = lang.code().to_string();
        async move {
            prefs::store(i18n::LANG_COOKIE, "lang", &code);
            // Signed-in accounts remember the language; failures do not block.
            let _ = api::set_language(Some(code)).await;
            #[cfg(feature = "hydrate")]
            let _ = window().location().reload();
        }
    });
    view! {
        <div class="lang-switch" role="radiogroup" aria-label=t("Sprache")>
            {Lang::ALL
                .into_iter()
                .map(|option| {
                    view! {
                        <button
                            role="radio"
                            title=option.native_name()
                            aria-checked=if current == option { "true" } else { "false" }
                            class:active=current == option
                            on:click=move |_| {
                                if option != current {
                                    switch.dispatch(option);
                                }
                            }
                        >
                            {option.code().to_uppercase()}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

#[component]
fn SidebarAccount() -> impl IntoView {
    let session = expect_context::<Session>();
    view! {
        <Transition fallback=|| ()>
            {move || {
                session
                    .0
                    .get()
                    .flatten()
                    .map(|user| {
                        let initials = util::initials(&user.display_name);
                        view! {
                            <div class="account">
                                <a href="/konto" class="account-link" title=t("Konto")>
                                    <span class="avatar" aria-hidden="true">{initials}</span>
                                    <span class="account-text nav-label">
                                        <span class="account-name">{user.display_name.clone()}</span>
                                        <span class="account-role">{util::role_label(user.role)}</span>
                                    </span>
                                </a>
                                <form method="post" action="/abmelden">
                                    <button type="submit" class="icon-button" title=t("Abmelden")>
                                        <Icon name=IconName::Logout label=t("Abmelden") />
                                    </button>
                                </form>
                            </div>
                        }
                    })
            }}
        </Transition>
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
            <Title text=t("Nicht gefunden") />
            <h1>{t("Nicht gefunden")}</h1>
            <p>{t("Diese Seite gibt es nicht.")} " " <a href="/">{t("Zur Übersicht")}</a></p>
        </main>
    }
}

/// Whether the signed-in account may change content.
pub fn can_edit() -> Signal<bool> {
    let session = expect_context::<Session>();
    Signal::derive(move || session.0.get().flatten().is_some_and(|u| u.role.can_edit()))
}
