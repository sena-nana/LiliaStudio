//! 时间线：事件从早到晚连着读，可以只看一个角色或地点，拖动或 `Alt ↑/↓` 调整先后。

use std::sync::Arc;

use ameya_core::{
    domain::{entry_rich_text::entry_rich_text_to_plain_text, event::Event},
    services::timeline::{Slot, Timeline},
};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{column, computed, each, empty_state, row, when, widget, Computed, IntoView},
        Activate, ListItem, SelectOption, SemanticColorRole, Text,
    },
    theme::SpacingStep,
    widgets::{ReorderItem, ReorderList, ReorderListEvent},
};

use super::{
    experience::{part_in, told},
    muted, picker, primary, reading_column, reading_style, reading_title, section, Msg,
};
use crate::ui::{
    chosen, entity_key, first_sentence, parse_entity, send, slot_after, Kind, Shelf, Ui,
};

/// 两份清单之间可以互相拖动。
const GROUP: &str = "timeline";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Moment {
    id: String,
    time: String,
    title: String,
    text: String,
}

pub fn page(ui: Ui) -> impl IntoView {
    let who = computed(move || {
        ui.library.with(|library| {
            let places = Shelf::entry("地点").entry_type;
            let characters = library.characters.iter().map(|character| {
                (
                    Kind::Character.entity(&character.id),
                    character.name.clone(),
                )
            });
            let places = library
                .entries
                .iter()
                .filter(|entry| entry.entry_type == places)
                .map(|entry| (Kind::Entry.entity(&entry.id), entry.title.clone()));
            std::iter::once(SelectOption::new("", "所有人"))
                .chain(
                    characters
                        .chain(places)
                        .map(|(entity, name)| SelectOption::new(entity_key(&entity), name)),
                )
                .collect::<Vec<_>>()
        })
    });
    let dated = computed(move || moments(ui, false));
    let undated = computed(move || moments(ui, true));
    let none = move || ui.library.with(|library| library.events.is_empty());
    column().css(css! { width: 100%; height: 100%; }).children((
        when(none, || {
            super::centered(
                empty_state("时间线上还没有事件")
                    .message(Some(Arc::from("事件从早到晚排在这里，拖动可以调整先后。")))
                    .icon(tabler::TIMELINE)
                    .action(primary("新建事件", Msg::New(Shelf::of(Kind::Event)))),
            )
        }),
        when(
            move || !none(),
            move || {
                reading_column((
                    reading_title(
                        "时间线",
                        (
                            picker("只看", tabler::USER, move || who.get(), ui.timeline_who),
                            primary("新建事件", Msg::New(Shelf::of(Kind::Event))),
                        ),
                    ),
                    when(
                        move || dated.with(Vec::is_empty) && undated.with(Vec::is_empty),
                        || {
                            column()
                                .css(css! { padding: 0 theme(space-xxxl); })
                                .children(muted("没有相关的事件。"))
                        },
                    ),
                    list(ui, "时间线", dated, false),
                    when(
                        move || !undated.with(Vec::is_empty),
                        move || {
                            column()
                                .css(css! { width: 100%; padding: theme(space-xl) 0 0 0; gap: theme(space-xxs); })
                                .children((
                                    column()
                                        .css(css! { padding: 0 theme(space-xxxl); })
                                        .children(section("还没排时间")),
                                    list(ui, "还没排时间", undated, true),
                                ))
                        },
                    ),
                ))
            },
        )
        .grow(),
    ))
}

fn list(ui: Ui, label: &'static str, rows: Computed<Vec<Moment>>, undated: bool) -> impl IntoView {
    widget(
        ReorderList::default()
            .live_rows(true)
            .label(label)
            .spacing_step(SpacingStep::Xxs)
            .transfer_group(GROUP),
    )
    .bind(move |list| {
        list.items = rows.with(|rows| {
            rows.iter()
                .map(|row| ReorderItem::new(row.id.as_str(), row.title.as_str()))
                .collect()
        });
    })
    .on_cx(move |_, event: &ReorderListEvent, cx| match event {
        ReorderListEvent::Select(id) => {
            cx.dispatch_program_all(Msg::Open(Kind::Event.entity(id)));
        }
        ReorderListEvent::Reorder { source, before } => {
            let slot = match before {
                _ if undated => Slot::Undated,
                Some(before) => Slot::Before(before.to_string()),
                // 只看一部分事件时，拖到最后是排在看得到的最后一个之后。
                None => rows.with(|rows| {
                    let last = rows.iter().rev().find(|row| *row.id != **source);
                    ui.library.with(|library| {
                        last.map_or(Slot::Last, |last| {
                            slot_after(library, source, Some(&last.id))
                        })
                    })
                }),
            };
            cx.dispatch_program_all(Msg::Arrange(source.to_string(), slot));
        }
        _ => {}
    })
    .children(each(rows, Moment::clone, entry))
}

/// 时间写在左侧定宽的一列，右侧连着读。
fn entry(moment: Moment) -> impl IntoView {
    let content = told(&moment.title, &moment.text);
    let mut when_style = reading_style();
    when_style.set_foreground(Some(SemanticColorRole::Muted));
    widget(
        ListItem::new("")
            .accessible_name(moment.title)
            .auto_height(true),
    )
    .css(css! { padding: theme(space-md) theme(space-xxxl); border-radius: theme(radius-md); })
    .on_cx(send::<_, Activate>(Msg::Open(
        Kind::Event.entity(&moment.id),
    )))
    .children(
        row()
            .css(css! { gap: theme(space-xxxl); width: 100%; align-items: flex-start; })
            .children((
                column()
                    .css(css! { width: 128px; flex-shrink: 0; })
                    .children(widget(Text::new(moment.time).style(when_style))),
                column()
                    .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                    .children(widget(
                        Text::new("").content(content).style(reading_style()),
                    )),
            )),
    )
}

fn moments(ui: Ui, undated: bool) -> Vec<Moment> {
    let who = parse_entity(&chosen(ui.timeline_who));
    ui.library.with(|library| {
        let timeline = Timeline::new(library);
        let events: Vec<&Event> = if undated {
            library
                .events
                .iter()
                .filter(|event| event.undated)
                .collect()
        } else {
            timeline.events().to_vec()
        };
        events
            .into_iter()
            .filter_map(|event| {
                let text = match &who {
                    Some(who) => part_in(library, &event.id, who)?,
                    None => [&event.description, &event.outcome]
                        .into_iter()
                        .map(|text| first_sentence(&entry_rich_text_to_plain_text(text)))
                        .find(|text| !text.is_empty())
                        .unwrap_or_default(),
                };
                Some(Moment {
                    id: event.id.clone(),
                    time: event.time_label.clone(),
                    title: event.title.clone(),
                    text,
                })
            })
            .collect()
    })
}
