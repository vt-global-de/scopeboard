use leptos::prelude::*;

use crate::i18n::t;
use leptos_meta::Title;
use leptos_router::components::A;
use scopeboard_core::model::{ConflictResolution, DraftStatus, DraftSummary, FieldConflict, MergeSide};

use crate::api::{discard_draft, error_text, list_drafts, retry_draft};
use crate::components::{ErrorBox, Loading, NoticeBar, use_confirm};
use crate::util::{Notice, format_time, outcome_notice};
use crate::{can_edit, use_live};

/// Changes that could not be committed yet: the remote was unavailable or a
/// concurrent change touched the same fields.
#[component]
pub fn DraftsPage() -> impl IntoView {
    let live = use_live();
    let drafts = Resource::new(move || live.get(), |_| list_drafts(None));
    let notice = RwSignal::new(None::<Notice>);
    view! {
        <Title text=t("Entwürfe") />
        <div class="page-head">
            <h1>{t("Entwürfe")}</h1>
        </div>
        <p class="muted">
            {t("Änderungen, die noch nicht im gemeinsamen Stand sind. Nicht erreichbare Remotes werden automatisch erneut versucht; ")}
            {t("Konflikte brauchen eine Entscheidung pro Feld.")}
        </p>
        <NoticeBar notice />
        <Transition fallback=|| view! { <Loading /> }>
            {move || Suspend::new(async move {
                match drafts.await {
                    Ok(list) if list.is_empty() => view! { <p class="empty">{t("Keine offenen Entwürfe.")}</p> }.into_any(),
                    Ok(list) => list.into_iter().map(|d| view! { <DraftItem draft=d notice /> }).collect_view().into_any(),
                    Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                }
            })}
        </Transition>
    }
}

#[component]
fn DraftItem(draft: DraftSummary, notice: RwSignal<Option<Notice>>) -> impl IntoView {
    let live = use_live();
    let editable = can_edit();
    let id = draft.id;
    let choices: Vec<(String, RwSignal<MergeSide>)> =
        draft.conflicts.iter().map(|c| (c.field.clone(), RwSignal::new(MergeSide::Ours))).collect();
    let choices = StoredValue::new(choices);

    let retry = Action::new(move |_: &()| {
        let resolutions: Vec<ConflictResolution> = choices.with_value(|c| {
            c.iter().map(|(field, side)| ConflictResolution { field: field.clone(), side: side.get_untracked() }).collect()
        });
        async move {
            let result = retry_draft(id, resolutions).await;
            live.bump();
            result
        }
    });
    Effect::new(move |_| match retry.value().get() {
        Some(Ok(outcome)) => notice.set(Some(outcome_notice(&outcome))),
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });
    let dialog = use_confirm();
    let discard = Action::new(move |_: &()| async move {
        let result = discard_draft(id).await;
        live.bump();
        result
    });
    Effect::new(move |_| match discard.value().get() {
        Some(Ok(())) => notice.set(Some(Notice::Ok(t("Entwurf verworfen.").into()))),
        Some(Err(e)) => notice.set(Some(Notice::Error(error_text(&e)))),
        None => {}
    });

    let conflict = draft.status == DraftStatus::Conflict;
    let target_link = draft
        .target
        .clone()
        .filter(|t| t.contains('-') && !t.contains('.'))
        .map(|card| format!("/p/{}/karte/{card}", draft.project));
    view! {
        <article class="card draft" class:conflict=conflict>
            <div class="history-head">
                <b>{draft.description.clone()}</b>
                <span class="badge">{if conflict { "Konflikt" } else { "Wartet auf Repo" }}</span>
            </div>
            <p class="muted small">
                <A href=format!("/p/{}", draft.project)>{draft.project.clone()}</A>
                {target_link.map(|href| view! { " · " <A href=href>{draft.target.clone().unwrap_or_default()}</A> })}
                " · " {draft.username.clone()} " · " {format_time(draft.updated_at)}
            </p>
            {draft.reason.clone().map(|r| view! { <p class="small">{r}</p> })}
            {(!draft.conflicts.is_empty()).then(|| {
                view! {
                    <div class="conflicts">
                        {draft
                            .conflicts
                            .iter()
                            .enumerate()
                            .map(|(i, c)| {
                                let side = choices.with_value(|ch| ch[i].1);
                                view! { <ConflictField conflict=c.clone() side name=format!("draft-{id}-{i}") /> }
                            })
                            .collect_view()}
                    </div>
                }
            })}
            <Show when=move || editable.get()>
                <div class="actions">
                    <button class="primary" disabled=move || retry.pending().get() on:click=move |_| { retry.dispatch(()); }>
                        {if conflict { t("Mit dieser Auswahl speichern") } else { t("Jetzt erneut versuchen") }}
                    </button>
                    <button
                        class="danger"
                        disabled=move || discard.pending().get()
                        on:click=move |_| {
                            dialog.ask(t("Diesen Entwurf verwerfen? Die Änderung geht verloren."), t("Verwerfen"), move || {
                                discard.dispatch(());
                            });
                        }
                    >
                        {t("Verwerfen")}
                    </button>
                </div>
            </Show>
        </article>
    }
}

#[component]
fn ConflictField(conflict: FieldConflict, side: RwSignal<MergeSide>, name: String) -> impl IntoView {
    let show = |v: &Option<String>| v.clone().unwrap_or_else(|| t("(entfernt)").into());
    view! {
        <fieldset class="conflict">
            <legend>{conflict.label.clone()}</legend>
            <label class="choice" class:chosen=move || side.get() == MergeSide::Ours>
                <input type="radio" name=name.clone() checked=true on:change=move |_| side.set(MergeSide::Ours) />
                <span>{t("Meine Fassung")}</span>
                <pre>{show(&conflict.ours)}</pre>
            </label>
            <label class="choice" class:chosen=move || side.get() == MergeSide::Theirs>
                <input type="radio" name=name on:change=move |_| side.set(MergeSide::Theirs) />
                <span>{t("Aktueller Stand")}</span>
                <pre>{show(&conflict.theirs)}</pre>
            </label>
        </fieldset>
    }
}
