//! 时间线：事件按顺序从早到晚排列，可按参与角色筛选。

use std::sync::Arc;

use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{column, computed, each, empty_state, row, when, widget, IntoView},
        Activate, InteractiveCard, SelectOption,
    },
    theme::space,
};

use super::{body, choice, muted, page_column, page_title, primary, section, Msg};
use crate::ui::{entity_key, send, title_of, Kind, Shelf, Ui};
use ameya_core::domain::{entry_rich_text::entry_rich_text_to_plain_text, relation::EntityRef};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Moment {
    id: String,
    time: String,
    title: String,
    place: String,
    people: String,
    outcome: String,
}

pub fn page(ui: Ui) -> impl IntoView {
    let who = computed(move || {
        ui.library.with(|library| {
            let mut options = vec![SelectOption::new("", "全部角色")];
            options.extend(library.characters.iter().map(|character| {
                SelectOption::new(
                    entity_key(&Kind::Character.entity(&character.id)),
                    character.name.clone(),
                )
            }));
            options
        })
    });
    let moments = computed(move || moments(ui));
    let none = move || ui.library.with(|library| library.events.is_empty());
    column().css(css! { width: 100%; height: 100%; }).children((
        when(none, || {
            super::centered(
                empty_state("时间线上还没有事件")
                    .message(Some(Arc::from("事件按「时间线顺序」从早到晚排在这里。")))
                    .icon(tabler::TIMELINE)
                    .action(primary("新建事件", Msg::New(Shelf::of(Kind::Event)))),
            )
        }),
        when(
            move || !none(),
            move || {
                page_column((
                    page_title(
                        "时间线",
                        (
                            column().css(css! { width: 180px; }).children(choice(
                                "参与角色",
                                who,
                                ui.timeline_who,
                            )),
                            primary("新建事件", Msg::New(Shelf::of(Kind::Event))),
                        ),
                    ),
                    when(
                        move || moments.with(Vec::is_empty),
                        || muted("这个角色没有参与任何事件。"),
                    ),
                    each(moments, Moment::clone, entry).gap(space::XS),
                ))
            },
        )
        .grow(),
    ))
}

/// 时间写在左侧定宽的一列，事件整行可点开。
fn entry(moment: Moment) -> impl IntoView {
    let details = [moment.place, moment.people]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let details = (!details.is_empty()).then(|| muted(details));
    let outcome = (!moment.outcome.is_empty()).then(|| body(moment.outcome));
    widget(InteractiveCard::new())
        .css(css! { width: 100%; border-width: 0; padding: theme(space-lg) theme(space-xl); })
        .on_cx(send::<_, Activate>(Msg::Open(Kind::Event.entity(&moment.id))))
        .children(
            row()
                .css(css! { gap: theme(space-page); width: 100%; align-items: flex-start; })
                .children((
                    column()
                        .css(css! { width: 128px; flex-shrink: 0; })
                        .children(muted(moment.time)),
                    column()
                        .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; gap: theme(space-xs); align-items: flex-start; })
                        .children((section(moment.title), details, outcome)),
                )),
        )
}

fn moments(ui: Ui) -> Vec<Moment> {
    let who = ui.timeline_who.get().unwrap_or_default();
    ui.library.with(|library| {
        let mut events: Vec<_> = library.events.iter().collect();
        events.sort_by(|a, b| (a.sort_key, &a.title).cmp(&(b.sort_key, &b.title)));
        events
            .into_iter()
            .filter_map(|event| {
                let people: Vec<EntityRef> = library
                    .participants
                    .iter()
                    .filter(|item| item.event_id == event.id)
                    .map(|item| EntityRef {
                        entity_type: item.entity_type.clone(),
                        entity_id: item.entity_id.clone(),
                    })
                    .collect();
                if !who.is_empty() && !people.iter().any(|item| entity_key(item) == *who) {
                    return None;
                }
                Some(Moment {
                    id: event.id.clone(),
                    time: if event.time_label.is_empty() {
                        format!("第 {} 位", event.sort_key)
                    } else {
                        event.time_label.clone()
                    },
                    title: event.title.clone(),
                    place: event.location.clone(),
                    people: people
                        .iter()
                        .filter_map(|item| title_of(library, item))
                        .collect::<Vec<_>>()
                        .join("、"),
                    outcome: entry_rich_text_to_plain_text(&event.outcome),
                })
            })
            .collect()
    })
}
