use leptos::prelude::*;

use crate::i18n::{Lang, column_name, column_name_in, lang, t, tf};
use leptos_meta::Title;
use leptos_router::components::{A, Outlet};
use leptos_router::hooks::use_params_map;
use scopeboard_core::model::{BoardSettings, BoardView, ColumnDef, ImportPreview, RepoSetting, WriteOutcome};

use crate::api::{
    error_text, get_board, get_context, get_history, get_scope, get_settings, preview_import, run_import, save_scope,
    save_settings,
};
use crate::components::{ErrorBox, Loading, Markdown, NoticeBar};
use crate::util::{Notice, format_time, outcome_notice, short, source_label};
use crate::{can_edit, use_live};

/// The current project, shared by the pages below `/p/:slug`.
#[derive(Clone, Copy)]
pub struct ProjectCtx {
    pub slug: Memo<String>,
    pub board: Resource<Result<BoardView, ServerFnError>>,
}

#[component]
pub fn ProjectLayout() -> impl IntoView {
    let params = use_params_map();
    let slug = Memo::new(move |_| params.read().get("slug").unwrap_or_default());
    let live = use_live();
    let board = Resource::new(move || (slug.get(), live.get()), |(slug, _)| get_board(slug));
    provide_context(ProjectCtx { slug, board });

    let link = move |path: &'static str| move || format!("/p/{}{path}", slug.get());
    view! {
        <div class="project-head">
            <Transition fallback=|| view! { <h1>" "</h1> }>
                {move || Suspend::new(async move {
                    board.await.ok().map(|b| {
                        view! {
                            <h1>{b.name.clone()} " " <span class="key">{b.key.clone()}</span></h1>
                            <p class="muted">{b.description.clone()}</p>
                            <div class="repos">
                                {b.repos
                                    .iter()
                                    .map(|r| match &r.web_url {
                                        Some(url) => view! { <a href=url.clone() target="_blank" rel="noopener">{r.remote.clone()}</a> }.into_any(),
                                        None => view! { <code>{r.remote.clone()}</code> }.into_any(),
                                    })
                                    .collect_view()}
                            </div>
                        }
                    })
                })}
            </Transition>
            <nav class="tabs">
                <A href=link("") exact=true>{t("Board")}</A>
                <A href=link("/scope")>{t("Scope")}</A>
                <A href=link("/verlauf")>{t("Verlauf")}</A>
                <A href=link("/kontext")>{t("KI-Kontext")}</A>
                <Show when=move || can_edit().get()>
                    <A href=link("/import")>{t("Import")}</A>
                    <A href=link("/einstellungen")>{t("Einstellungen")}</A>
                </Show>
            </nav>
        </div>
        <Outlet />
    }
}

// ---- scope ------------------------------------------------------------------

#[component]
pub fn ScopePage() -> impl IntoView {
    let ctx = expect_context::<ProjectCtx>();
    let live = use_live();
    let scope = Resource::new(move || (ctx.slug.get(), live.get()), |(slug, _)| get_scope(slug));
    let editing = RwSignal::new(false);
    let draft = RwSignal::new(String::new());
    let base = RwSignal::new(String::new());
    let notice = RwSignal::new(None::<Notice>);

    let save = Action::new(move |_: &()| {
        let (slug, base, content) = (ctx.slug.get_untracked(), base.get_untracked(), draft.get_untracked());
        async move {
            let result = save_scope(slug, base, content).await;
            live.bump();
            result
        }
    });
    Effect::new(move |_| {
        if let Some(result) = save.value().get() {
            match result {
                Ok(outcome) => {
                    if matches!(outcome, WriteOutcome::Saved { .. } | WriteOutcome::Unchanged) {
                        editing.set(false);
                    }
                    notice.set(Some(outcome_notice(&outcome)));
                }
                Err(e) => notice.set(Some(Notice::Error(error_text(&e)))),
            }
        }
    });

    view! {
        <Title text=t("Scope") />
        <NoticeBar notice />
        <Transition fallback=|| view! { <Loading /> }>
            {move || Suspend::new(async move {
                match scope.await {
                    Ok(doc) => {
                        let empty = doc.content.trim().is_empty();
                        let doc = StoredValue::new(doc);
                        view! {
                            <Show
                                when=move || editing.get()
                                fallback=move || {
                                    view! {
                                        <div class="doc-actions">
                                            <Show when=move || can_edit().get()>
                                                <button on:click=move |_| {
                                                    doc.with_value(|d| {
                                                        draft.set(d.content.clone());
                                                        base.set(d.version.clone());
                                                    });
                                                    editing.set(true);
                                                }>{t("Bearbeiten")}</button>
                                            </Show>
                                        </div>
                                        {if empty {
                                            view! { <p class="muted">{t("Noch kein Scope beschrieben.")}</p> }.into_any()
                                        } else {
                                            view! { <article class="card doc"><Markdown source=doc.with_value(|d| d.content.clone()) /></article> }.into_any()
                                        }}
                                    }
                                }
                            >
                                <form
                                    class="editor"
                                    on:submit=move |ev| {
                                        ev.prevent_default();
                                        save.dispatch(());
                                    }
                                >
                                    <textarea class="markdown-input" bind:value=draft rows="28"></textarea>
                                    <div class="actions">
                                        <button type="submit" class="primary" disabled=move || save.pending().get()>{t("Speichern")}</button>
                                        <button type="button" on:click=move |_| editing.set(false)>{t("Abbrechen")}</button>
                                    </div>
                                </form>
                            </Show>
                        }
                            .into_any()
                    }
                    Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                }
            })}
        </Transition>
    }
}

// ---- history ----------------------------------------------------------------

#[component]
pub fn HistoryPage() -> impl IntoView {
    let ctx = expect_context::<ProjectCtx>();
    let live = use_live();
    let history = Resource::new(move || (ctx.slug.get(), live.get()), |(slug, _)| get_history(slug));
    view! {
        <Title text=t("Verlauf") />
        <Transition fallback=|| view! { <Loading /> }>
            {move || Suspend::new(async move {
                match history.await {
                    Ok(commits) if commits.is_empty() => view! { <p class="muted">{t("Noch keine Änderungen.")}</p> }.into_any(),
                    Ok(commits) => {
                        view! {
                            <ol class="history">
                                {commits
                                    .into_iter()
                                    .map(|c| {
                                        view! {
                                            <li>
                                                <div class="history-head">
                                                    <b>{c.summary.clone()}</b>
                                                    <code>{short(&c.id).to_string()}</code>
                                                </div>
                                                <div class="muted small">
                                                    {format_time(c.time)} " · " {c.author.clone()} " · " {source_label(c.source)}
                                                </div>
                                                <div class="files small">
                                                    {c.files.iter().map(|f| view! { <code>{f.clone()}</code> }).collect_view()}
                                                </div>
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ol>
                        }
                            .into_any()
                    }
                    Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                }
            })}
        </Transition>
    }
}

// ---- AI context ---------------------------------------------------------------

#[component]
pub fn ContextPage() -> impl IntoView {
    let ctx = expect_context::<ProjectCtx>();
    let live = use_live();
    let context = Resource::new(move || (ctx.slug.get(), live.get()), |(slug, _)| get_context(slug));
    let copied = RwSignal::new(false);
    view! {
        <Title text=t("KI-Kontext") />
        <p class="muted">
            {t("Dieser Text fasst Scope, offene Karten und Arbeitsregeln für eine KI-Sitzung zusammen. ")}
            {t("Werkzeuge holen ihn mit einem API-Token über ")}
            <code>{move || format!("GET /api/v1/projects/{}/context", ctx.slug.get())}</code>
            "."
        </p>
        <Transition fallback=|| view! { <Loading /> }>
            {move || Suspend::new(async move {
                match context.await {
                    Ok(c) => {
                        let text = c.markdown.clone();
                        let copy_text = text.clone();
                        view! {
                            <div class="doc-actions">
                                <button on:click=move |_| {
                                    copy_to_clipboard(&copy_text);
                                    copied.set(true);
                                }>{move || if copied.get() { t("Kopiert") } else { t("In die Zwischenablage") }}</button>
                            </div>
                            <textarea class="markdown-input" readonly rows="30">{text}</textarea>
                        }
                            .into_any()
                    }
                    Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                }
            })}
        </Transition>
    }
}

fn copy_to_clipboard(text: &str) {
    #[cfg(feature = "hydrate")]
    {
        let _ = window().navigator().clipboard().write_text(text);
    }
    #[cfg(not(feature = "hydrate"))]
    let _ = text;
}

// ---- import -------------------------------------------------------------------

#[component]
pub fn ImportPage() -> impl IntoView {
    let ctx = expect_context::<ProjectCtx>();
    let live = use_live();
    let markdown = RwSignal::new(String::new());
    let with_scope = RwSignal::new(true);
    let preview = RwSignal::new(None::<ImportPreview>);
    let notice = RwSignal::new(None::<Notice>);

    let check = Action::new(move |_: &()| {
        let (slug, text) = (ctx.slug.get_untracked(), markdown.get_untracked());
        async move { preview_import(slug, text).await }
    });
    Effect::new(move |_| match check.value().get() {
        Some(Ok(p)) => {
            preview.set(Some(p));
            notice.set(None);
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });

    let import = Action::new(move |_: &()| {
        let (slug, text, scope) = (ctx.slug.get_untracked(), markdown.get_untracked(), with_scope.get_untracked());
        async move {
            let result = run_import(slug, text, scope).await;
            live.bump();
            result
        }
    });
    Effect::new(move |_| match import.value().get() {
        Some(Ok(outcome)) => {
            if matches!(outcome, WriteOutcome::Saved { .. }) {
                preview.set(None);
                markdown.set(String::new());
            }
            notice.set(Some(outcome_notice(&outcome)));
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });

    view! {
        <Title text=t("Import") />
        <p class="muted">
            {t("Übernimmt einen bestehenden Markdown-Plan: Aufgaben der obersten Ebene (")}
            <code>"- [ ] …"</code>
            {t(") werden Karten, erledigte Aufgaben landen in der Erledigt-Spalte, die nächste Überschrift wird Label. ")}
            {t("Der restliche Text kann als Scope übernommen werden.")}
        </p>
        <NoticeBar notice />
        <textarea class="markdown-input" rows="16" placeholder=t("Markdown einfügen …") bind:value=markdown></textarea>
        <div class="actions">
            <button on:click=move |_| { check.dispatch(()); } disabled=move || check.pending().get()>{t("Vorschau")}</button>
        </div>
        {move || {
            preview
                .get()
                .map(|p| {
                    let count = p.cards.len();
                    let has_scope = !p.scope.trim().is_empty();
                    view! {
                        <div class="card">
                            <h2>{tf("{0} Karten", &[&count])}</h2>
                            <table class="table">
                                <thead><tr><th>{t("Titel")}</th><th>{t("Status")}</th><th>{t("Labels")}</th></tr></thead>
                                <tbody>
                                    {p.cards
                                        .iter()
                                        .map(|c| view! { <tr><td>{c.title.clone()}</td><td>{c.status.clone()}</td><td>{c.labels.join(", ")}</td></tr> })
                                        .collect_view()}
                                </tbody>
                            </table>
                            {has_scope.then(|| view! {
                                <label class="check">
                                    <input type="checkbox" bind:checked=with_scope />
                                    {t(" Übrigen Text als Scope übernehmen (ersetzt den bisherigen Scope)")}
                                </label>
                            })}
                            <div class="actions">
                                <button class="primary" on:click=move |_| { import.dispatch(()); } disabled=move || import.pending().get() || count == 0>
                                    {t("Importieren")}
                                </button>
                            </div>
                        </div>
                    }
                })
        }}
    }
}

// ---- settings -----------------------------------------------------------------

/// Editable column lines; standard names appear in the interface language.
fn columns_text(lang: Lang, columns: &[ColumnDef]) -> String {
    columns
        .iter()
        .map(|c| {
            let name = column_name_in(lang, &c.id, &c.name);
            match c.limit {
                Some(limit) => format!("{} | {name} | {limit}", c.id),
                None => format!("{} | {name}", c.id),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_columns(text: &str) -> Result<Vec<ColumnDef>, String> {
    let mut columns = Vec::new();
    for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        let parts: Vec<&str> = line.split('|').map(str::trim).collect();
        let (id, name) = match parts.as_slice() {
            [id, name, ..] if !id.is_empty() && !name.is_empty() => (*id, *name),
            _ => return Err(tf("Zeile {0}: erwartet wird `id | Name` oder `id | Name | Limit`.", &[&(n + 1)])),
        };
        let limit = match parts.get(2).filter(|l| !l.is_empty()) {
            Some(l) => Some(l.parse::<u32>().map_err(|_| tf("Zeile {0}: Das Limit muss eine Zahl sein.", &[&(n + 1)]))?),
            None => None,
        };
        columns.push(ColumnDef { id: id.to_string(), name: name.to_string(), limit });
    }
    Ok(columns)
}

fn repos_text(repos: &[RepoSetting]) -> String {
    repos
        .iter()
        .map(|r| match &r.path {
            Some(path) => format!("{} | {path}", r.remote),
            None => r.remote.clone(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_repos(text: &str) -> Vec<RepoSetting> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let (remote, path) = line.split_once('|').map_or((line, ""), |(r, p)| (r, p));
            RepoSetting { remote: remote.trim().to_string(), path: Some(path.trim().to_string()).filter(|p| !p.is_empty()) }
        })
        .collect()
}

#[component]
pub fn SettingsPage() -> impl IntoView {
    let ctx = expect_context::<ProjectCtx>();
    let live = use_live();
    // Not tied to live updates: the form must not be reset while editing.
    let settings = Resource::new(move || ctx.slug.get(), get_settings);
    let notice = RwSignal::new(None::<Notice>);
    let name = RwSignal::new(String::new());
    let key = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let columns = RwSignal::new(String::new());
    let done = RwSignal::new(String::new());
    let repos = RwSignal::new(String::new());
    let base = RwSignal::new(String::new());
    let loaded = RwSignal::new(false);

    Effect::new(move |_| {
        if let Some(Ok((s, version))) = settings.get() {
            name.set(s.name);
            key.set(s.key);
            description.set(s.description);
            columns.set(columns_text(lang(), &s.columns));
            done.set(s.done_status);
            repos.set(repos_text(&s.repos));
            base.set(version);
            loaded.set(true);
        }
    });

    let save = Action::new(move |settings: &BoardSettings| {
        let (slug, base, settings) = (ctx.slug.get_untracked(), base.get_untracked(), settings.clone());
        async move {
            let result = save_settings(slug, base, settings).await;
            live.bump();
            result
        }
    });
    Effect::new(move |_| match save.value().get() {
        Some(Ok(outcome)) => {
            if let WriteOutcome::Saved { version: Some(v), .. } = &outcome {
                base.set(v.clone());
            }
            notice.set(Some(outcome_notice(&outcome)));
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        match parse_columns(&columns.get_untracked()) {
            Ok(cols) => {
                save.dispatch(BoardSettings {
                    name: name.get_untracked(),
                    key: key.get_untracked(),
                    description: description.get_untracked(),
                    columns: cols,
                    done_status: done.get_untracked(),
                    repos: parse_repos(&repos.get_untracked()),
                });
            }
            Err(e) => notice.set(Some(Notice::Error(e))),
        }
    };

    view! {
        <Title text=t("Einstellungen") />
        <NoticeBar notice />
        <Transition fallback=|| view! { <Loading /> }>
            {move || Suspend::new(async move {
                match settings.await {
                    Ok(_) => view! {
                        <form class="card form-grid" on:submit=submit>
                            <label>{t("Name")} <input type="text" bind:value=name required /></label>
                            <label>
                                {t("Kartenpräfix")}
                                <input type="text" bind:value=key required pattern="[A-Z][A-Z0-9]{0,9}" />
                                <small class="muted">{t("Gilt für neue Karten; bestehende IDs bleiben.")}</small>
                            </label>
                            <label class="wide">{t("Beschreibung")} <input type="text" bind:value=description /></label>
                            <label class="wide">
                                {t("Spalten")}
                                <textarea rows="7" bind:value=columns></textarea>
                                <small class="muted">
                                    {t("Eine Spalte pro Zeile: ")} <code>"id | Name | WIP-Limit"</code>
                                    {t(". Die ID ist der Status in den Karten; Spalten mit Karten lassen sich nicht entfernen.")}
                                </small>
                            </label>
                            <label>
                                {t("Erledigt-Spalte")}
                                <select on:change:target=move |ev| done.set(ev.target().value()) prop:value=move || done.get()>
                                    {move || {
                                        parse_columns(&columns.get())
                                            .unwrap_or_default()
                                            .into_iter()
                                            .map(|c| {
                                                let selected = c.id == done.get_untracked();
                                                view! { <option value=c.id.clone() selected=selected>{column_name(&c.id, &c.name)}</option> }
                                            })
                                            .collect_view()
                                    }}
                                </select>
                            </label>
                            <label class="wide">
                                {t("Code-Repos")}
                                <textarea rows="3" bind:value=repos></textarea>
                                <small class="muted">
                                    {t("Ein Remote pro Zeile, optional mit Pfad des alten Plans: ")}
                                    <code>"https://gitlab…/gruppe/repo.git | docs/PLAN.md"</code>
                                    {t(". VS Code findet das Projekt darüber.")}
                                </small>
                            </label>
                            <div class="actions wide">
                                <button type="submit" class="primary" disabled=move || save.pending().get() || !loaded.get()>{t("Speichern")}</button>
                            </div>
                        </form>
                    }
                    .into_any(),
                    Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                }
            })}
        </Transition>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_lines_round_trip() {
        let cols = parse_columns("todo | Bereit\n\nreview | Prüfung | 3\n").unwrap();
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[1].limit, Some(3));
        assert_eq!(columns_text(Lang::De, &cols), "todo | Bereit\nreview | Prüfung | 3");
        assert_eq!(columns_text(Lang::En, &cols), "todo | Ready\nreview | Review | 3");
        assert!(parse_columns("nur-id").is_err());
        assert!(parse_columns("a | A | x").is_err());
    }

    #[test]
    fn repo_lines() {
        let repos = parse_repos("https://h/g/r.git | docs/PLAN.md\nhttps://h/g/s.git");
        assert_eq!(repos[0].path.as_deref(), Some("docs/PLAN.md"));
        assert_eq!(repos[1].path, None);
        assert_eq!(repos_text(&repos), "https://h/g/r.git | docs/PLAN.md\nhttps://h/g/s.git");
    }
}
