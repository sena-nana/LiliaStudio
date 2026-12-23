use std::sync::Arc;

use nana_ui::{
    css,
    runtime::{
        view::{column, computed, each, empty_state, row, when, widget, IntoView},
        Activate, Icons, InteractiveCard, SelectOption,
    },
};

use super::{action, body, choice, muted, page_header, scroll, section, Msg};
use crate::ui::{entity_key, send, title_of, Kind, Ui};
use ameya_core::domain::relation::EntityRef;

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
    column().css(css! { width: 100%; height: 100%; }).children((
        page_header(
            "时间线",
            row()
                .css(css! { gap: theme(space-md); align-items: center; })
                .children((
                    choice("参与角色", who, ui.timeline_who),
                    action("新建事件", Msg::New(Kind::Event)),
                )),
        ),
        when(
            move || moments.with(Vec::is_empty),
            move || {
                super::centered(
                    empty_state("时间线上还没有事件")
                        .message(Some(Arc::from(
                            "新建事件后会按「时间线顺序」从早到晚排列；也可以放宽角色筛选。",
                        )))
                        .icon(Icons::Activity),
                )
            },
        ),
        scroll(
            column()
                .css(css! { padding: theme(space-xxxl) theme(space-page) theme(space-page) theme(space-page); width: 100%; max-width: 860px; })
                .children(each(moments, |moment| moment.clone(), card).gap(4)),
        ),
    ))
}

fn card(moment: Moment) -> impl IntoView {
    let details = [moment.place, moment.people]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let details = (!details.is_empty()).then(|| muted(details));
    let outcome = (!moment.outcome.is_empty()).then(|| body(moment.outcome));
    row().css(css! { gap: theme(space-xxxl); width: 100%; align-items: stretch; }).children((
        column()
            .css(css! { width: 132px; flex-shrink: 0; padding-top: 13px; align-items: flex-end; })
            .children(muted(moment.time)),
        widget(InteractiveCard::new())
            .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; padding: theme(space-lg) theme(space-xxl); })
            .on_cx(send::<_, Activate>(Msg::Open(Kind::Event.entity(&moment.id))))
            .children(
                column()
                    .css(css! { width: 100%; gap: theme(space-xs); align-items: flex-start; })
                    .children((section(moment.title), details, outcome)),
            ),
    ))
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
                    outcome: event.outcome.clone(),
                })
            })
            .collect()
    })
}
