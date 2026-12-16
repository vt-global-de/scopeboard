//! Administration: shared head with tabs, access log and system overview.
//! The account list lives in `users.rs`.

use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::hooks::use_location;
use scopeboard_core::model::{AccessEvent, AccessLogEntry, AccessLogQuery, SystemInfo};

use crate::api::{error_text, get_access_log, get_log_retention, get_system_info, set_log_retention};
use crate::components::{ErrorBox, Loading, NoticeBar};
use crate::i18n::{t, tf};
use crate::util::{Notice, event_detail, event_label, format_bytes, format_time};

/// Title of an administration page with the tabs of the area.
#[component]
pub fn AdminHead(title: &'static str) -> impl IntoView {
    let location = use_location();
    let tabs = [("/admin/konten", t("Konten")), ("/admin/protokoll", t("Zugriffsprotokoll")), ("/admin/system", t("System"))];
    view! {
        <div class="page-head">
            <div>
                <span class="eyebrow">{t("Administration")}</span>
                <h1>{title}</h1>
            </div>
        </div>
        <nav class="tabs admin-tabs" aria-label=t("Administration")>
            {tabs
                .into_iter()
                .map(|(href, label)| {
                    let current = move || (location.pathname.get() == href).then_some("page");
                    view! { <a href=href aria-current=current>{label}</a> }
                })
                .collect_view()}
        </nav>
    }
}

// ---- access log -----------------------------------------------------------------

/// Percent-encodes a query parameter value.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Link to the CSV export with the filter of the page.
fn export_href(query: &AccessLogQuery) -> String {
    let mut params = Vec::new();
    let mut push = |name: &str, value: Option<&str>| {
        if let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) {
            params.push(format!("{name}={}", encode(value)));
        }
    };
    push("from", query.from.as_deref());
    push("to", query.to.as_deref());
    push("username", query.username.as_deref());
    push("event", query.event.map(AccessEvent::as_str));
    let mut href = "/api/v1/admin/access-log.csv".to_string();
    if !params.is_empty() {
        href.push('?');
        href.push_str(&params.join("&"));
    }
    href
}

fn non_empty(value: String) -> Option<String> {
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}

#[component]
pub fn AccessLogPage() -> impl IntoView {
    let from = RwSignal::new(String::new());
    let to = RwSignal::new(String::new());
    let username = RwSignal::new(String::new());
    let event = RwSignal::new(String::new());
    let applied = RwSignal::new(AccessLogQuery::default());
    let first = Resource::new(move || applied.get(), get_access_log);
    // Further pages loaded with "load more", appended below the first one.
    let extra = RwSignal::new(Vec::<AccessLogEntry>::new());
    let more = RwSignal::new(None::<bool>);
    let notice = RwSignal::new(None::<Notice>);

    let load_more = Action::new(move |before: &i64| {
        let query = AccessLogQuery { before_id: Some(*before), ..applied.get_untracked() };
        async move { get_access_log(query).await }
    });
    Effect::new(move |_| match load_more.value().get() {
        Some(Ok(page)) => {
            extra.update(|list| list.extend(page.entries));
            more.set(Some(page.more));
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    let apply = move || {
        extra.set(Vec::new());
        more.set(None);
        applied.set(AccessLogQuery {
            from: non_empty(from.get_untracked()),
            to: non_empty(to.get_untracked()),
            username: non_empty(username.get_untracked()),
            event: AccessEvent::parse(&event.get_untracked()),
            before_id: None,
        });
    };
    let reset = move |_| {
        from.set(String::new());
        to.set(String::new());
        username.set(String::new());
        event.set(String::new());
        apply();
    };

    view! {
        <div class="admin-area">
            <Title text=t("Zugriffsprotokoll") />
            <AdminHead title=t("Zugriffsprotokoll") />
            <NoticeBar notice />
            <form
                class="card filters"
                on:submit=move |ev| {
                    ev.prevent_default();
                    apply();
                }
            >
                <label>{t("Von")} <input type="date" bind:value=from /></label>
                <label>{t("Bis")} <input type="date" bind:value=to /></label>
                <label>{t("Konto")} <input type="text" bind:value=username placeholder=t("Benutzername") /></label>
                <label>
                    {t("Ereignis")}
                    <select on:change:target=move |ev| event.set(ev.target().value()) prop:value=move || event.get()>
                        <option value="">{t("Alle")}</option>
                        {AccessEvent::ALL
                            .into_iter()
                            .map(|e| view! { <option value=e.as_str()>{event_label(e)}</option> })
                            .collect_view()}
                    </select>
                </label>
                <div class="filter-actions">
                    <button type="submit" class="primary">{t("Filtern")}</button>
                    <button type="button" on:click=reset>{t("Zurücksetzen")}</button>
                    <a class="button" href=move || export_href(&applied.get()) download="">{t("Als CSV exportieren")}</a>
                </div>
            </form>
            <Transition fallback=|| view! { <Loading /> }>
                {move || Suspend::new(async move {
                    match first.await {
                        Ok(page) if page.entries.is_empty() => {
                            view! { <p class="empty">{t("Keine Einträge für diesen Filter.")}</p> }.into_any()
                        }
                        Ok(page) => {
                            let first_more = page.more;
                            let first_entries = page.entries;
                            let last_first = first_entries.last().map(|e| e.id);
                            view! {
                                <div class="card table-card">
                                    <table class="table access-log">
                                        <thead>
                                            <tr>
                                                <th>{t("Zeit")}</th>
                                                <th>{t("Ereignis")}</th>
                                                <th>{t("Ergebnis")}</th>
                                                <th>{t("Konto")}</th>
                                                <th>{t("Durch")}</th>
                                                <th>{t("Adresse")}</th>
                                                <th>{t("Details")}</th>
                                            </tr>
                                        </thead>
                                        <tbody>
                                            {first_entries.into_iter().map(|entry| view! { <LogRow entry /> }).collect_view()}
                                            {move || extra.get().into_iter().map(|entry| view! { <LogRow entry /> }).collect_view()}
                                        </tbody>
                                    </table>
                                    <Show when=move || more.get().unwrap_or(first_more)>
                                        <div class="actions">
                                            <button
                                                disabled=move || load_more.pending().get()
                                                on:click=move |_| {
                                                    let before = extra.with_untracked(|list| list.last().map(|e| e.id)).or(last_first);
                                                    if let Some(before) = before {
                                                        load_more.dispatch(before);
                                                    }
                                                }
                                            >
                                                {t("Weitere laden")}
                                            </button>
                                        </div>
                                    </Show>
                                </div>
                            }
                            .into_any()
                        }
                        Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                    }
                })}
            </Transition>
            <Retention />
        </div>
    }
}

#[component]
fn LogRow(entry: AccessLogEntry) -> impl IntoView {
    let failed = entry.event.is_failure();
    view! {
        <tr class:failed=failed>
            <td class="small nowrap">{format_time(entry.at)}</td>
            <td>{event_label(entry.event)}</td>
            <td>
                {if failed {
                    view! { <span class="badge fail">{t("Abgewiesen")}</span> }.into_any()
                } else {
                    view! { <span class="badge ok">{t("Erfolgreich")}</span> }.into_any()
                }}
            </td>
            <td>{entry.username.clone()}</td>
            <td>{entry.actor.clone().unwrap_or_default()}</td>
            <td><code>{entry.client.clone()}</code></td>
            <td class="small">{event_detail(entry.event, &entry.detail)}</td>
        </tr>
    }
}

/// How long log entries are kept.
#[component]
fn Retention() -> impl IntoView {
    let current = Resource::new(|| (), |_| get_log_retention());
    let days = RwSignal::new(String::new());
    let notice = RwSignal::new(None::<Notice>);
    Effect::new(move |_| {
        if let Some(Ok(value)) = current.get() {
            days.set(value.to_string());
        }
    });
    let save = Action::new(move |value: &u32| {
        let value = *value;
        async move { set_log_retention(value).await }
    });
    Effect::new(move |_| match save.value().get() {
        Some(Ok(())) => notice.set(Some(Notice::Ok(t("Aufbewahrung gespeichert.").into()))),
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    view! {
        <form
            class="card form-grid"
            on:submit=move |ev| {
                ev.prevent_default();
                match days.get_untracked().trim().parse::<u32>() {
                    Ok(value) => {
                        save.dispatch(value);
                    }
                    Err(_) => notice.set(Some(Notice::Error(t("Bitte eine Anzahl Tage eingeben.").into()))),
                }
            }
        >
            <h2 class="wide">{t("Aufbewahrung")}</h2>
            <NoticeBar notice />
            <p class="wide muted">
                {t("Ältere Einträge werden stündlich automatisch gelöscht. Abgelaufene Sitzungen ebenso.")}
            </p>
            <label>
                {t("Einträge aufbewahren (Tage)")}
                <input type="number" min="1" max="3650" required bind:value=days />
            </label>
            <div class="actions wide">
                <button type="submit" class="primary" disabled=move || save.pending().get()>{t("Speichern")}</button>
            </div>
        </form>
    }
}

// ---- system -------------------------------------------------------------------

#[component]
pub fn SystemPage() -> impl IntoView {
    let version = RwSignal::new(0u32);
    let info = Resource::new(move || version.get(), |_| get_system_info());
    view! {
        <div class="admin-area">
            <Title text=t("System") />
            <AdminHead title=t("System") />
            <div class="actions">
                <button on:click=move |_| version.update(|v| *v += 1)>{t("Aktualisieren")}</button>
            </div>
            <Transition fallback=|| view! { <Loading /> }>
                {move || Suspend::new(async move {
                    match info.await {
                        Ok(info) => view! { <SystemCards info /> }.into_any(),
                        Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                    }
                })}
            </Transition>
        </div>
    }
}

fn fact(label: &'static str, value: impl IntoView + 'static) -> impl IntoView {
    view! {
        <dt>{label}</dt>
        <dd>{value}</dd>
    }
}

#[component]
fn SystemCards(info: SystemInfo) -> impl IntoView {
    let storage = info.storage;
    let mode = if storage.mode == "remote" { t("Remote") } else { t("Lokal") };
    let head: String = storage.head.chars().take(12).collect();
    let never = || t("noch nie").to_string();
    view! {
        <div class="admin-grid">
            <section class="card">
                <h2>{t("Anwendung")}</h2>
                <dl class="facts">
                    {fact(t("Version"), format!("v{}", info.version))}
                    {fact(t("Aktive Sitzungen"), info.active_sessions)}
                    {fact(t("Konten"), info.accounts)}
                </dl>
            </section>
            <section class="card">
                <h2>{t("Planungs-Repo")}</h2>
                <dl class="facts">
                    {fact(t("Git-Modus"), mode)}
                    {fact(t("Branch"), view! { <code>{storage.branch.clone()}</code> })}
                    {fact(t("Stand"), view! { <code>{head}</code> })}
                    {storage.remote.clone().map(|remote| fact(t("Remote"), view! { <code>{remote}</code> }))}
                    {(storage.mode == "remote")
                        .then(|| fact(t("Letzter Abruf"), storage.last_fetch_at.map(format_time).unwrap_or_else(never)))}
                    {fact(t("Offene Entwürfe"), storage.pending_drafts)}
                    {fact(t("Speicherbelegung"), format_bytes(info.repo_size))}
                </dl>
                {storage.last_error.clone().map(|error| view! { <div class="notice error">{t("Letzter Fehler: ")} {error}</div> })}
            </section>
            <section class="card">
                <h2>{t("Datenbank")}</h2>
                <dl class="facts">
                    {fact(
                        t("Status"),
                        if info.database_ok {
                            view! { <span class="badge ok">{t("Erreichbar")}</span> }.into_any()
                        } else {
                            view! { <span class="badge fail">{t("Nicht erreichbar")}</span> }.into_any()
                        },
                    )}
                    {fact(t("PostgreSQL"), info.postgres_version.clone())}
                    {fact(t("Schema-Version"), info.schema_version)}
                    {fact(t("Größe"), info.database_size.map_or_else(|| t("nicht verfügbar").to_string(), |b| format_bytes(b as u64)))}
                </dl>
            </section>
            <section class="card">
                <h2>{t("Zugriffsprotokoll")}</h2>
                <dl class="facts">
                    {fact(t("Einträge"), info.log_entries)}
                    {fact(t("Aufbewahrung"), tf("{0} Tage", &[&info.log_retention_days]))}
                </dl>
                <p><a href="/admin/protokoll">{t("Zum Zugriffsprotokoll")}</a></p>
            </section>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_links() {
        assert_eq!(export_href(&AccessLogQuery::default()), "/api/v1/admin/access-log.csv");
        let query = AccessLogQuery {
            from: Some("2026-12-01".into()),
            to: Some(" ".into()),
            username: Some("max muster".into()),
            event: Some(AccessEvent::LoginFailed),
            before_id: Some(5),
        };
        assert_eq!(export_href(&query), "/api/v1/admin/access-log.csv?from=2026-12-01&username=max%20muster&event=login_failed");
    }
}
