use leptos::prelude::*;

use crate::i18n::{column_name, t, tf};
use leptos_meta::Title;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;
use scopeboard_core::ids::{format_card_id, key_from_name, slugify, unique_key};
use scopeboard_core::model::{ProjectSummary, StorageStatus, WriteOutcome};

use crate::api::{create_project, error_text, get_storage_status, list_projects};
use crate::components::{ErrorBox, Loading, NoticeBar};
use crate::util::{Notice, format_time, outcome_notice, short, source_label};
use crate::{can_edit, use_live};

#[component]
pub fn ProjectsPage() -> impl IntoView {
    let live = use_live();
    let projects = Resource::new(move || live.get(), |_| list_projects());
    let status = Resource::new(move || live.get(), |_| get_storage_status());
    let creating = RwSignal::new(false);

    view! {
        <Title text=t("Projekte") />
        <div class="page-head">
            <h1>{t("Projekte")}</h1>
            <Show when=move || can_edit().get()>
                <button class="primary" on:click=move |_| creating.update(|c| *c = !*c)>
                    {t("Neues Projekt")}
                </button>
            </Show>
        </div>
        <Show when=move || creating.get()>
            <NewProjectForm on_close=move || creating.set(false) />
        </Show>
        <Transition fallback=|| ()>
            {move || Suspend::new(async move { status.await.ok().map(|s| view! { <StorageLine status=s /> }) })}
        </Transition>
        <Transition fallback=|| view! { <Loading /> }>
            {move || Suspend::new(async move {
                match projects.await {
                    Ok(list) if list.is_empty() => {
                        view! {
                            <div class="empty">
                                <p>{t("Noch keine Projekte.")}</p>
                                <p class="muted">
                                    {t("Lege ein Projekt an oder lege Ordner unter ")}
                                    <code>"projekte/"</code>
                                    {t(" im Planungs-Repo an.")}
                                </p>
                            </div>
                        }
                            .into_any()
                    }
                    Ok(list) => {
                        view! {
                            <div class="project-grid">
                                {list.into_iter().map(|p| view! { <ProjectTile project=p /> }).collect_view()}
                            </div>
                        }
                            .into_any()
                    }
                    Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                }
            })}
        </Transition>
    }
}

#[component]
fn StorageLine(status: StorageStatus) -> impl IntoView {
    let mode = if status.mode == "remote" { t("Remote-Repo") } else { t("Lokales Repo") };
    let remote = status.remote.clone().unwrap_or_default();
    let fetched = status.last_fetch_at.map(format_time);
    let drafts = status.pending_drafts;
    view! {
        <div class="storage" class:degraded=status.last_error.is_some()>
            <span>{mode} " · " <code>{status.branch.clone()}</code> " @ " <code>{short(&status.head).to_string()}</code></span>
            {(!remote.is_empty()).then(|| view! { <span class="muted">{remote}</span> })}
            {fetched.map(|time| view! { <span class="muted">{t("Abgeglichen: ")} {time}</span> })}
            {status.last_error.clone().map(|e| view! { <span class="warn">{t("Remote nicht erreichbar: ")} {e}</span> })}
            {(drafts > 0).then(|| view! { <A href="/entwuerfe" attr:class="warn">{tf("{0} offene Entwürfe", &[&drafts])}</A> })}
        </div>
    }
}

#[component]
fn ProjectTile(project: ProjectSummary) -> impl IntoView {
    let href = format!("/p/{}", project.slug);
    let percent = (project.done * 100).checked_div(project.total).unwrap_or(0);
    let last = project.last_change.clone();
    view! {
        <A href=href attr:class="card project-tile">
            <div class="tile-head">
                <h2>{project.name.clone()}</h2>
                <span class="key">{project.key.clone()}</span>
            </div>
            <p class="muted desc">{project.description.clone()}</p>
            <div class="progress" title=tf("{0} von {1} erledigt", &[&project.done, &project.total])>
                <div class="bar" style=format!("width: {percent}%")></div>
            </div>
            <ul class="column-counts">
                {project
                    .columns
                    .iter()
                    .map(|c| view! { <li><span>{column_name(&c.id, &c.name)}</span> <b>{c.count}</b></li> })
                    .collect_view()}
            </ul>
            {last.map(|c| {
                view! {
                    <p class="muted small">
                        {format_time(c.time)} " · " {c.author.clone()} " · " {source_label(c.source)}
                    </p>
                }
            })}
            {(project.problems > 0).then(|| view! { <p class="warn small">{tf("{0} Dateien nicht lesbar", &[&project.problems])}</p> })}
        </A>
    }
}

#[component]
fn NewProjectForm(on_close: impl Fn() + Send + Sync + Clone + 'static) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let slug = RwSignal::new(String::new());
    let key = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let slug_touched = RwSignal::new(false);
    let key_touched = RwSignal::new(false);
    let notice = RwSignal::new(None::<Notice>);
    let live = use_live();
    let navigate = use_navigate();
    // Keys in use, so the proposal is unique (the server checks again).
    let taken = Resource::new(
        || (),
        |_| async { list_projects().await.map(|list| list.into_iter().map(|p| p.key).collect::<Vec<_>>()).unwrap_or_default() },
    );

    Effect::new(move |_| {
        let n = name.get();
        let taken = taken.get().unwrap_or_default();
        if !slug_touched.get_untracked() {
            slug.set(slugify(&n));
        }
        if !key_touched.get_untracked() {
            let proposal = key_from_name(&n);
            key.set(if n.trim().is_empty() { String::new() } else { unique_key(&proposal, &taken) });
        }
    });

    let create = Action::new(move |_: &()| {
        let (n, s, k, d) = (name.get_untracked(), slug.get_untracked(), key.get_untracked(), description.get_untracked());
        async move { create_project(n, s, k, d).await }
    });
    Effect::new(move |_| {
        if let Some(result) = create.value().get() {
            match result {
                Ok(outcome @ WriteOutcome::Saved { .. }) => {
                    notice.set(Some(outcome_notice(&outcome)));
                    live.bump();
                    navigate(&format!("/p/{}", slug.get_untracked()), Default::default());
                }
                Ok(outcome) => notice.set(Some(outcome_notice(&outcome))),
                Err(e) => notice.set(Some(Notice::Error(error_text(&e)))),
            }
        }
    });

    let close = on_close.clone();
    view! {
        <form
            class="card form-grid"
            on:submit=move |ev| {
                ev.prevent_default();
                create.dispatch(());
            }
        >
            <h2>{t("Neues Projekt")}</h2>
            <NoticeBar notice />
            <label>{t("Name")} <input type="text" bind:value=name required maxlength="120" /></label>
            <label>
                {t("Ordner (Slug)")}
                <input type="text" bind:value=slug on:input=move |_| slug_touched.set(true) required pattern="[a-z0-9][a-z0-9-]*" />
            </label>
            <label>
                {t("Kartenpräfix")}
                <input type="text" bind:value=key on:input=move |_| key_touched.set(true) required pattern="[A-Z][A-Z0-9]{0,9}" />
                <small class="muted">
                    {move || {
                        let k = key.get();
                        if k.is_empty() {
                            t("Karten bekommen fortlaufende IDs mit diesem Präfix.").to_string()
                        } else {
                            tf("Karten heißen {0}, {1} …", &[&format_card_id(&k, 1), &format_card_id(&k, 2)])
                        }
                    }}
                </small>
            </label>
            <label class="wide">{t("Beschreibung")} <input type="text" bind:value=description maxlength="300" /></label>
            <div class="actions wide">
                <button type="submit" class="primary" disabled=move || create.pending().get()>{t("Anlegen")}</button>
                <button type="button" on:click=move |_| close()>{t("Abbrechen")}</button>
            </div>
        </form>
    }
}
