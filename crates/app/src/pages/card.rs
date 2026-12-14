use leptos::prelude::*;

use crate::i18n::{column_name, t, tf};
use leptos_meta::Title;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map};
use scopeboard_core::model::{CardDetail, CardInput, ColumnDef, WriteOutcome};

use super::project::ProjectCtx;
use crate::api::{
    delete_card, error_text, get_card, get_card_history, get_card_version, move_card, restore_card, save_card, toggle_task,
};
use crate::components::{ErrorBox, Loading, Markdown, NoticeBar, use_confirm};
use crate::util::{Notice, format_time, outcome_notice, parse_labels, short, source_label};
use crate::{can_edit, use_live};

#[component]
pub fn CardPage() -> impl IntoView {
    let ctx = expect_context::<ProjectCtx>();
    let params = use_params_map();
    let id = Memo::new(move |_| params.read().get("id").unwrap_or_default());
    let live = use_live();
    let card = Resource::new(move || (ctx.slug.get(), id.get(), live.get()), |(slug, id, _)| get_card(slug, id));
    let notice = RwSignal::new(None::<Notice>);
    let editing = RwSignal::new(false);
    let show_history = RwSignal::new(false);

    view! {
        <div class="crumbs">
            <A href=move || format!("/p/{}", ctx.slug.get())>{t("← Board")}</A>
        </div>
        <NoticeBar notice />
        <Transition fallback=|| view! { <Loading /> }>
            {move || Suspend::new(async move {
                let columns = ctx.board.await.map(|b| b.columns).unwrap_or_default();
                match card.await {
                    Ok(detail) => {
                        let title = format!("{} {}", detail.id, detail.title);
                        let detail = StoredValue::new(detail);
                        let columns = StoredValue::new(columns);
                        view! {
                            <Title text=title />
                            <Show
                                when=move || editing.get()
                                fallback=move || view! { <CardView detail=detail.get_value() columns=columns.get_value() notice editing /> }
                            >
                                <CardEditor detail=detail.get_value() columns=columns.get_value() notice editing />
                            </Show>
                            <div class="actions">
                                <button class="link" on:click=move |_| show_history.update(|v| *v = !*v)>
                                    {move || if show_history.get() { t("Verlauf ausblenden") } else { t("Verlauf anzeigen") }}
                                </button>
                            </div>
                            <Show when=move || show_history.get()>
                                <CardHistory detail=detail.get_value() notice />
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

#[component]
fn CardView(
    detail: CardDetail,
    columns: Vec<ColumnDef>,
    notice: RwSignal<Option<Notice>>,
    editing: RwSignal<bool>,
) -> impl IntoView {
    let editable = can_edit();
    let live = use_live();
    let navigate = use_navigate();
    let detail = StoredValue::new(detail);
    let (slug, id, version) = detail.with_value(|d| (d.project.clone(), d.id.clone(), d.version.clone()));

    let report = move |result: Result<WriteOutcome, ServerFnError>| match result {
        Ok(WriteOutcome::Saved { merged: false, .. } | WriteOutcome::Unchanged) => notice.set(None),
        Ok(outcome) => notice.set(Some(outcome_notice(&outcome))),
        Err(e) => notice.set(Some(Notice::Error(error_text(&e)))),
    };

    let toggle = Action::new(move |index: &usize| {
        let index = *index;
        let (slug, id, version) = detail.with_value(|d| (d.project.clone(), d.id.clone(), d.version.clone()));
        async move {
            let result = toggle_task(slug, id, version, index).await;
            live.bump();
            result
        }
    });
    Effect::new(move |_| {
        if let Some(result) = toggle.value().get() {
            report(result);
        }
    });

    let status_change = Action::new(move |status: &String| {
        let status = status.clone();
        let (slug, id, version) = detail.with_value(|d| (d.project.clone(), d.id.clone(), d.version.clone()));
        async move {
            let result = move_card(slug, id, version, status, None).await;
            live.bump();
            result
        }
    });
    Effect::new(move |_| {
        if let Some(result) = status_change.value().get() {
            report(result);
        }
    });

    let dialog = use_confirm();
    let delete = Action::new(move |_: &()| {
        let (slug, id, version) = (slug.clone(), id.clone(), version.clone());
        async move {
            let result = delete_card(slug, id, version).await;
            live.bump();
            result
        }
    });
    Effect::new(move |_| {
        if let Some(result) = delete.value().get() {
            match result {
                Ok(WriteOutcome::Saved { .. }) => {
                    let slug = detail.with_value(|d| d.project.clone());
                    navigate(&format!("/p/{slug}"), Default::default());
                }
                other => report(other),
            }
        }
    });

    // Clicks on checkboxes of the rendered Markdown toggle the task.
    let on_body_click = move |ev: leptos::ev::MouseEvent| {
        use wasm_bindgen::JsCast;
        let Some(input) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) else {
            return;
        };
        let Some(index) = input.get_attribute("data-task").and_then(|v| v.parse::<usize>().ok()) else {
            return;
        };
        ev.prevent_default();
        if editable.get_untracked() && !toggle.pending().get_untracked() {
            toggle.dispatch(index);
        }
    };

    let d = detail.get_value();
    let current_status = d.status.clone();
    let status_name = columns.iter().find(|c| c.id == d.status).map_or(d.status.clone(), |c| column_name(&c.id, &c.name));
    view! {
        <article class="card card-detail">
            <header class="card-detail-head">
                <div>
                    <span class="card-id">{d.id.clone()}</span>
                    <h1>{d.title.clone()}</h1>
                    <div class="tile-meta">
                        {d.labels.iter().map(|l| view! { <span class="label">{l.clone()}</span> }).collect_view()}
                    </div>
                </div>
                <div class="card-detail-side">
                    <Show
                        when=move || editable.get()
                        fallback={
                            let status_name = status_name.clone();
                            move || view! { <span class="status">{status_name.clone()}</span> }
                        }
                    >
                        <select
                            class="status"
                            disabled=move || status_change.pending().get()
                            on:change:target=move |ev| {
                                status_change.dispatch(ev.target().value());
                            }
                        >
                            {columns
                                .iter()
                                .map(|c| view! { <option value=c.id.clone() selected=c.id == current_status>{column_name(&c.id, &c.name)}</option> })
                                .collect_view()}
                        </select>
                        <button on:click=move |_| editing.set(true)>{t("Bearbeiten")}</button>
                        <button
                            class="danger"
                            disabled=move || delete.pending().get()
                            on:click=move |_| {
                                dialog.ask(t("Diese Karte löschen? Sie bleibt im Git-Verlauf erhalten."), t("Löschen"), move || {
                                    delete.dispatch(());
                                });
                            }
                        >
                            {t("Löschen")}
                        </button>
                    </Show>
                </div>
            </header>
            <div class="card-body" class:busy=move || toggle.pending().get() on:click=on_body_click>
                {if d.body.trim().is_empty() {
                    view! { <p class="muted">{t("Keine Beschreibung.")}</p> }.into_any()
                } else {
                    view! { <Markdown source=d.body.clone() interactive=true /> }.into_any()
                }}
            </div>
            <footer class="muted small">
                <code>{d.path.clone()}</code>
                {t(" · Fassung ")}
                <code>{short(&d.version).to_string()}</code>
            </footer>
        </article>
    }
}

#[component]
fn CardEditor(
    detail: CardDetail,
    columns: Vec<ColumnDef>,
    notice: RwSignal<Option<Notice>>,
    editing: RwSignal<bool>,
) -> impl IntoView {
    let live = use_live();
    let title = RwSignal::new(detail.title.clone());
    let status = RwSignal::new(detail.status.clone());
    let labels = RwSignal::new(detail.labels.join(", "));
    let body = RwSignal::new(detail.body.clone());
    let (slug, id, version) = (detail.project.clone(), detail.id.clone(), detail.version.clone());

    let save = Action::new(move |_: &()| {
        let input = CardInput {
            title: title.get_untracked(),
            status: status.get_untracked(),
            labels: parse_labels(&labels.get_untracked()),
            body: body.get_untracked(),
            order: None,
        };
        let (slug, id, version) = (slug.clone(), id.clone(), version.clone());
        async move {
            let result = save_card(slug, id, version, input).await;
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

    let current = detail.status.clone();
    view! {
        <form
            class="card form-grid editor"
            on:submit=move |ev| {
                ev.prevent_default();
                save.dispatch(());
            }
        >
            <label class="wide">{t("Titel")} <input type="text" bind:value=title required maxlength="200" /></label>
            <label>
                {t("Status")}
                <select on:change:target=move |ev| status.set(ev.target().value())>
                    {columns
                        .iter()
                        .map(|c| view! { <option value=c.id.clone() selected=c.id == current>{column_name(&c.id, &c.name)}</option> })
                        .collect_view()}
                </select>
            </label>
            <label>{t("Labels")} <input type="text" bind:value=labels placeholder=t("durch Komma getrennt") /></label>
            <label class="wide">
                {t("Beschreibung (Markdown)")}
                <textarea class="markdown-input" rows="22" bind:value=body></textarea>
                <small class="muted">
                    {t("Abschnitte mit ")} <code>"## "</code>
                    {t(" werden getrennt zusammengeführt, wenn jemand gleichzeitig ändert. ")}
                    <code>"## Nächster Schritt"</code> {t(" erscheint auf dem Board.")}
                </small>
            </label>
            <div class="actions wide">
                <button type="submit" class="primary" disabled=move || save.pending().get()>{t("Speichern")}</button>
                <button type="button" on:click=move |_| editing.set(false)>{t("Abbrechen")}</button>
            </div>
        </form>
    }
}

#[component]
fn CardHistory(detail: CardDetail, notice: RwSignal<Option<Notice>>) -> impl IntoView {
    let live = use_live();
    let editable = can_edit();
    let (slug, id, current) = (detail.project.clone(), detail.id.clone(), detail.version.clone());
    let history = {
        let (slug, id) = (slug.clone(), id.clone());
        Resource::new(move || live.get(), move |_| get_card_history(slug.clone(), id.clone()))
    };
    let selected = RwSignal::new(None::<String>);
    let preview = {
        let (slug, id) = (slug.clone(), id.clone());
        Resource::new(
            move || selected.get(),
            move |version| {
                let (slug, id) = (slug.clone(), id.clone());
                async move {
                    match version {
                        Some(v) => get_card_version(slug, id, v).await.map(Some),
                        None => Ok(None),
                    }
                }
            },
        )
    };
    let restore = Action::new(move |from: &String| {
        let (slug, id, base, from) = (slug.clone(), id.clone(), current.clone(), from.clone());
        async move {
            let result = restore_card(slug, id, base, from).await;
            live.bump();
            result
        }
    });
    Effect::new(move |_| match restore.value().get() {
        Some(Ok(outcome)) => {
            selected.set(None);
            notice.set(Some(outcome_notice(&outcome)));
        }
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    let current_version = detail.version.clone();

    view! {
        <section class="card">
            <h2>{t("Verlauf")}</h2>
            <Transition fallback=|| view! { <Loading /> }>
                {
                    let current_version = current_version.clone();
                    move || {
                        let current_version = current_version.clone();
                        Suspend::new(async move {
                            match history.await {
                                Ok(revisions) => view! {
                                    <ol class="history">
                                        {revisions
                                            .into_iter()
                                            .map(|r| {
                                                let version = r.version.clone();
                                                let is_current = version.as_deref() == Some(current_version.as_str());
                                                view! {
                                                    <li class:current=is_current>
                                                        <div class="history-head">
                                                            <b>{r.commit.summary.clone()}</b>
                                                            {match version {
                                                                Some(v) => {
                                                                    let v2 = v.clone();
                                                                    view! {
                                                                        <button class="link" on:click=move |_| selected.set(Some(v2.clone()))>
                                                                            {if is_current { t("aktuell") } else { t("anzeigen") }}
                                                                        </button>
                                                                    }
                                                                        .into_any()
                                                                }
                                                                None => view! { <span class="muted">{t("gelöscht")}</span> }.into_any(),
                                                            }}
                                                        </div>
                                                        <div class="muted small">
                                                            {format_time(r.commit.time)} " · " {r.commit.author.clone()} " · "
                                                            {source_label(r.commit.source)}
                                                        </div>
                                                    </li>
                                                }
                                            })
                                            .collect_view()}
                                    </ol>
                                }
                                .into_any(),
                                Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                            }
                        })
                    }
                }
            </Transition>
            <Transition fallback=|| ()>
                {move || Suspend::new(async move {
                    match preview.await {
                        Ok(Some(old)) => {
                            let from = old.version.clone();
                            view! {
                                <div class="card old-version">
                                    <div class="history-head">
                                        <b>{tf("Fassung {0}", &[&short(&old.version)])}</b>
                                        <span>
                                            <Show when=move || editable.get()>
                                                {
                                                    let from = from.clone();
                                                    view! {
                                                        <button
                                                            class="primary"
                                                            disabled=move || restore.pending().get()
                                                            on:click=move |_| { restore.dispatch(from.clone()); }
                                                        >
                                                            {t("Diese Fassung wiederherstellen")}
                                                        </button>
                                                    }
                                                }
                                            </Show>
                                            <button on:click=move |_| selected.set(None)>{t("Schließen")}</button>
                                        </span>
                                    </div>
                                    <h3>{old.title.clone()} " · " <span class="muted">{old.status.clone()}</span></h3>
                                    <Markdown source=old.body.clone() />
                                </div>
                            }
                                .into_any()
                        }
                        Ok(None) => ().into_any(),
                        Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                    }
                })}
            </Transition>
        </section>
    }
}
