use leptos::prelude::*;

use crate::i18n::{column_name, t};
use leptos_meta::Title;
use leptos_router::components::A;
use scopeboard_core::model::{BoardView, CardSummary, ColumnDef, WriteOutcome};

use super::project::ProjectCtx;
use crate::api::{create_card, error_text, move_card};
use crate::components::{ErrorBox, Loading, NoticeBar};
use crate::util::{Notice, outcome_notice};
use crate::{can_edit, use_live};

/// Data put on a dragged card: `id`, `version`.
const DRAG_TYPE: &str = "text/plain";

#[component]
pub fn BoardPage() -> impl IntoView {
    let ctx = expect_context::<ProjectCtx>();
    let notice = RwSignal::new(None::<Notice>);
    let live = use_live();

    let moving = Action::new(move |(slug, id, version, status, order): &(String, String, String, String, Option<f64>)| {
        let args = (slug.clone(), id.clone(), version.clone(), status.clone(), *order);
        async move {
            let result = move_card(args.0, args.1, args.2, args.3, args.4).await;
            live.bump();
            result
        }
    });
    Effect::new(move |_| {
        if let Some(result) = moving.value().get() {
            match result {
                Ok(WriteOutcome::Saved { .. } | WriteOutcome::Unchanged) => notice.set(None),
                Ok(outcome) => notice.set(Some(outcome_notice(&outcome))),
                Err(e) => notice.set(Some(Notice::Error(error_text(&e)))),
            }
        }
    });

    view! {
        <NoticeBar notice />
        <Transition fallback=|| view! { <Loading /> }>
            {move || Suspend::new(async move {
                match ctx.board.await {
                    Ok(board) => {
                        let on_move = move |id: String, version: String, status: String, order: Option<f64>| {
                            moving.dispatch((ctx.slug.get_untracked(), id, version, status, order));
                        };
                        view! { <Board board on_move notice /> }.into_any()
                    }
                    Err(e) => view! { <ErrorBox error=e /> }.into_any(),
                }
            })}
        </Transition>
    }
}

#[component]
fn Board(
    board: BoardView,
    on_move: impl Fn(String, String, String, Option<f64>) + Copy + Send + Sync + 'static,
    notice: RwSignal<Option<Notice>>,
) -> impl IntoView {
    let mut columns = board.columns.clone();
    let orphans: Vec<CardSummary> =
        board.cards.iter().filter(|c| !board.columns.iter().any(|col| col.id == c.status)).cloned().collect();
    if !orphans.is_empty() {
        columns.push(ColumnDef { id: String::new(), name: t("Unbekannter Status").into(), limit: None });
    }
    let title = board.name.clone();
    let problems = board.problems.clone();
    view! {
        <Title text=title />
        {(!problems.is_empty()).then(|| {
            view! {
                <div class="notice warn">
                    {t("Diese Dateien konnten nicht gelesen werden und fehlen im Board: ")}
                    {problems.join(", ")}
                </div>
            }
        })}
        <div class="board">
            {columns
                .into_iter()
                .map(|column| {
                    let mut cards: Vec<CardSummary> = if column.id.is_empty() {
                        orphans.clone()
                    } else {
                        board.cards.iter().filter(|c| c.status == column.id).cloned().collect()
                    };
                    cards.sort_by(|a, b| a.order.total_cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
                    view! { <Column slug=board.slug.clone() column cards on_move notice /> }
                })
                .collect_view()}
        </div>
    }
}

/// Order value for a card dropped before `target` (or at the end).
fn order_before(cards: &[CardSummary], dragged: &str, target: Option<&str>) -> f64 {
    let others: Vec<&CardSummary> = cards.iter().filter(|c| c.id != dragged).collect();
    match target.and_then(|t| others.iter().position(|c| c.id == t)) {
        Some(0) => others[0].order - 1.0,
        Some(i) => (others[i - 1].order + others[i].order) / 2.0,
        None => others.last().map_or(1.0, |c| c.order + 1.0),
    }
}

fn dragged_card(ev: &web_sys::DragEvent) -> Option<(String, String)> {
    let data = ev.data_transfer()?.get_data(DRAG_TYPE).ok()?;
    let (id, version) = data.split_once(' ')?;
    Some((id.to_string(), version.to_string()))
}

#[component]
fn Column(
    slug: String,
    column: ColumnDef,
    cards: Vec<CardSummary>,
    on_move: impl Fn(String, String, String, Option<f64>) + Copy + Send + Sync + 'static,
    notice: RwSignal<Option<Notice>>,
) -> impl IntoView {
    let editable = can_edit();
    let over = RwSignal::new(false);
    let count = cards.len();
    let over_limit = column.limit.is_some_and(|l| count as u32 > l);
    let status = column.id.clone();
    let droppable = !status.is_empty();
    let cards = StoredValue::new(cards);

    let drop_status = status.clone();
    let on_drop = move |ev: web_sys::DragEvent| {
        ev.prevent_default();
        over.set(false);
        if let Some((id, version)) = dragged_card(&ev) {
            let order = cards.with_value(|c| order_before(c, &id, None));
            on_move(id, version, drop_status.clone(), Some(order));
        }
    };

    view! {
        <section
            class="column"
            class:drop-target=move || over.get()
            class:over-limit=over_limit
            on:dragover=move |ev: web_sys::DragEvent| {
                if droppable && editable.get_untracked() {
                    ev.prevent_default();
                    over.set(true);
                }
            }
            on:dragleave=move |_| over.set(false)
            on:drop=on_drop
        >
            <header>
                <h2>{column_name(&column.id, &column.name)}</h2>
                <span class="count">
                    {match column.limit {
                        Some(limit) => format!("{count} / {limit}"),
                        None => count.to_string(),
                    }}
                </span>
            </header>
            <div class="cards">
                {cards
                    .get_value()
                    .into_iter()
                    .map(|card| {
                        let target = card.id.clone();
                        let drop_status = status.clone();
                        let on_card_drop = move |ev: web_sys::DragEvent| {
                            ev.prevent_default();
                            ev.stop_propagation();
                            over.set(false);
                            if drop_status.is_empty() {
                                return;
                            }
                            if let Some((id, version)) = dragged_card(&ev) {
                                if id == target {
                                    return;
                                }
                                let order = cards.with_value(|c| order_before(c, &id, Some(&target)));
                                on_move(id, version, drop_status.clone(), Some(order));
                            }
                        };
                        view! { <CardTile slug=slug.clone() card on_drop=on_card_drop /> }
                    })
                    .collect_view()}
            </div>
            {droppable.then(|| view! { <QuickAdd slug=slug.clone() status=status.clone() notice /> })}
        </section>
    }
}

#[component]
fn CardTile(slug: String, card: CardSummary, on_drop: impl Fn(web_sys::DragEvent) + Send + Sync + 'static) -> impl IntoView {
    let editable = can_edit();
    let href = format!("/p/{slug}/karte/{}", card.id);
    let payload = format!("{} {}", card.id, card.version);
    let checklist = (card.checklist.total > 0).then(|| format!("☑ {}/{}", card.checklist.done, card.checklist.total));
    let complete = card.checklist.total > 0 && card.checklist.done == card.checklist.total;
    view! {
        <article
            class="tile"
            draggable=move || if editable.get() { "true" } else { "false" }
            on:dragstart=move |ev: web_sys::DragEvent| {
                if let Some(dt) = ev.data_transfer() {
                    let _ = dt.set_data(DRAG_TYPE, &payload);
                    dt.set_effect_allowed("move");
                }
            }
            on:dragover=move |ev: web_sys::DragEvent| ev.prevent_default()
            on:drop=on_drop
        >
            <A href=href>
                <span class="card-id">{card.id.clone()}</span>
                <span class="card-title">{card.title.clone()}</span>
            </A>
            {card.next_step.clone().map(|s| view! { <p class="next-step">"→ " {s}</p> })}
            <div class="tile-meta">
                {card.labels.iter().map(|l| view! { <span class="label">{l.clone()}</span> }).collect_view()}
                {checklist.map(|c| view! { <span class="checklist" class:complete=complete>{c}</span> })}
            </div>
        </article>
    }
}

#[component]
fn QuickAdd(slug: String, status: String, notice: RwSignal<Option<Notice>>) -> impl IntoView {
    let editable = can_edit();
    let open = RwSignal::new(false);
    let title = RwSignal::new(String::new());
    let live = use_live();
    let add = Action::new(move |(slug, status, title): &(String, String, String)| {
        let args = (slug.clone(), status.clone(), title.clone());
        async move {
            let result = create_card(args.0, args.2, args.1).await;
            live.bump();
            result
        }
    });
    Effect::new(move |_| {
        if let Some(result) = add.value().get() {
            match result {
                Ok(WriteOutcome::Saved { .. }) => {
                    title.set(String::new());
                    notice.set(None);
                }
                Ok(outcome) => notice.set(Some(outcome_notice(&outcome))),
                Err(e) => notice.set(Some(Notice::Error(error_text(&e)))),
            }
        }
    });
    let slug = StoredValue::new(slug);
    let status = StoredValue::new(status);

    view! {
        <Show when=move || editable.get()>
            <Show
                when=move || open.get()
                fallback=move || view! { <button class="add-card" on:click=move |_| open.set(true)>{t("+ Karte")}</button> }
            >
                <form
                    class="quick-add"
                    on:submit=move |ev| {
                        ev.prevent_default();
                        let text = title.get_untracked();
                        if !text.trim().is_empty() {
                            add.dispatch((slug.get_value(), status.get_value(), text));
                        }
                    }
                >
                    <input type="text" placeholder=t("Titel der Karte") bind:value=title maxlength="200" autofocus />
                    <div class="actions">
                        <button type="submit" class="primary" disabled=move || add.pending().get()>{t("Anlegen")}</button>
                        <button type="button" on:click=move |_| open.set(false)>{t("Schließen")}</button>
                    </div>
                </form>
            </Show>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scopeboard_core::model::Checklist;

    fn card(id: &str, order: f64) -> CardSummary {
        CardSummary {
            id: id.into(),
            title: id.into(),
            status: "todo".into(),
            order,
            labels: vec![],
            checklist: Checklist { done: 0, total: 0 },
            next_step: None,
            version: String::new(),
        }
    }

    #[test]
    fn orders_between_neighbours() {
        let cards = vec![card("A-001", 1.0), card("A-002", 2.0), card("A-003", 3.0)];
        assert_eq!(order_before(&cards, "A-003", Some("A-002")), 1.5);
        assert_eq!(order_before(&cards, "A-003", Some("A-001")), 0.0);
        assert_eq!(order_before(&cards, "A-001", None), 4.0);
        assert_eq!(order_before(&cards, "X-001", None), 4.0);
        assert_eq!(order_before(&[], "X-001", None), 1.0);
        // Moving a card before its own successor keeps it between the neighbours.
        assert_eq!(order_before(&cards, "A-002", Some("A-003")), 2.0);
    }
}
