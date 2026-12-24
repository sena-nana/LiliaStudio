//! 档案里的经历：参与过的事件和它们带来的变化，按先后排成一句一行。

use std::sync::Arc;

use ameya_core::domain::relation::EntityRef;
use nana_ui::{
    css,
    runtime::{
        rich::{RichSpanStyle, RichText},
        view::{
            column, computed, dynamic, each, number_input, when, IntoView, NumberInputElExt,
            StorePath,
        },
        Icons, LengthSpec, SearchDropdownEvent, SemanticColorRole,
    },
    theme::TypeRole,
};

use super::{
    buttons, field, form_block, line, line_field, object_picker, primary, quiet, reading_section,
    tool, typed, Msg,
};
use crate::{
    forms::TraitFormStoreFields,
    ui::{entity_key, parse_entity, title_of, Kind, Ui},
};

/// 一行对应一个事件（在事件里则是一个参与者），参与身份和各条变化接成一段话。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Moment {
    other: EntityRef,
    title: String,
    text: String,
    /// 变化记录的编号和内容，用来逐条删除。
    changes: Vec<(String, String)>,
}

fn moments(ui: Ui, current: &EntityRef) -> Vec<Moment> {
    let viewing_event = Kind::of(current) == Some(Kind::Event);
    ui.library.with(|library| {
        let mut rows: Vec<Moment> = Vec::new();
        let mut add = |event: &str, who: EntityRef, text: String, change| {
            let event = Kind::Event.entity(event);
            let (here, other) = if viewing_event {
                (event, who)
            } else {
                (who, event)
            };
            if here != *current {
                return;
            }
            let at = rows
                .iter()
                .position(|row| row.other == other)
                .unwrap_or_else(|| {
                    rows.push(Moment {
                        title: title_of(library, &other).unwrap_or_else(|| "已删除的对象".into()),
                        other,
                        text: String::new(),
                        changes: Vec::new(),
                    });
                    rows.len() - 1
                });
            rows[at].text.push_str(&text);
            rows[at].changes.extend(change);
        };
        for item in &library.participants {
            let who = EntityRef {
                entity_type: item.entity_type.clone(),
                entity_id: item.entity_id.clone(),
            };
            let text = match item.role.trim() {
                "" => "参与其中。".into(),
                role => format!("身份是{role}。"),
            };
            add(&item.event_id, who, text, None);
        }
        for record in &library.growth.records {
            let change = format!("{} {}", record.trait_name, signed(record.delta));
            let text = match record.reason.trim().trim_end_matches('。') {
                "" => format!("{change}。"),
                reason => format!("{reason}（{change}）。"),
            };
            add(
                &record.source_event_id,
                Kind::Character.entity(&record.character_id),
                text,
                Some((record.id.clone(), change)),
            );
        }
        if !viewing_event {
            rows.sort_by_cached_key(|row| {
                library
                    .events
                    .iter()
                    .find(|event| event.id == row.other.entity_id)
                    .map_or((i64::MAX, String::new()), |event| {
                        (event.sort_key, event.title.clone())
                    })
            });
        }
        rows
    })
}

pub fn others(ui: Ui, current: &EntityRef) -> Vec<EntityRef> {
    moments(ui, current)
        .into_iter()
        .map(|row| row.other)
        .collect()
}

pub fn experience(ui: Ui) -> impl IntoView {
    dynamic(computed(move || ui.current()), move |current| {
        current.clone().map(|current| timeline(ui, current))
    })
}

fn timeline(ui: Ui, current: EntityRef) -> impl IntoView {
    let kind = Kind::of(&current);
    let character = kind == Some(Kind::Character);
    let name = if kind == Some(Kind::Event) {
        "参与者"
    } else {
        "经历"
    };
    let traits = computed({
        let id = current.entity_id.clone();
        move || {
            ui.library.with(|library| {
                library
                    .growth
                    .states
                    .get(&id)
                    .map_or(String::new(), |state| {
                        state
                            .values
                            .iter()
                            .map(|(name, value)| format!("{name} {}", signed(*value)))
                            .collect::<Vec<_>>()
                            .join("、")
                    })
            })
        }
    });
    let rows = computed(move || moments(ui, &current));
    // 事件的属性展开时，参与者在那里编辑，这里不重复列出。
    let listed = move || !rows.with(Vec::is_empty) && !(name == "参与者" && ui.details_open.get());
    when(
        move || listed() || ui.trait_open.get(),
        move || {
            let add = character.then(|| tool(Icons::Add, "记录变化", Msg::EditTrait(true)));
            reading_section(
                name,
                add,
                (
                    each(rows, Moment::clone, moment),
                    dynamic(traits, move |traits| {
                        (character && !traits.is_empty()).then(|| {
                            column()
                                .css(css! { width: 100%; padding: theme(space-sm) theme(space-xxxl); })
                                .children(typed(
                                    format!("累计下来：{traits}。"),
                                    TypeRole::CardTitle,
                                    SemanticColorRole::Muted,
                                ))
                        })
                    }),
                    when(ui.trait_open, move || trait_form(ui)),
                ),
            )
        },
    )
}

fn moment(row: Moment) -> impl IntoView {
    let content = RichText::builder()
        .push(&row.title, RichSpanStyle::new().weight(600))
        .plain(&format!("　{}", row.text))
        .build();
    let delete = row
        .changes
        .into_iter()
        .map(|(id, change)| {
            tool(
                Icons::Close,
                format!("删除「{change}」"),
                Msg::DeleteTrait(id),
            )
        })
        .collect::<Vec<_>>();
    line(row.title, content, delete, Msg::Open(row.other))
}

fn trait_form(ui: Ui) -> impl IntoView {
    let form = ui.trait_form;
    let chosen = move || {
        form.event_id().with(|id| {
            id.as_ref()
                .map(|id| entity_key(&Kind::Event.entity(id)).into())
        })
    };
    form_block(
        ui,
        (
            line_field("特质", "例如：勇气", form.trait_name()),
            field(
                "变化",
                number_input()
                    .label(Some(Arc::from("变化")))
                    .width(Some(LengthSpec::Fill))
                    .model(form.delta()),
            ),
            field(
                "起因事件",
                object_picker(ui, "选择事件", |kind, _| kind == Kind::Event, chosen).on(
                    move |event: &SearchDropdownEvent| {
                        if let SearchDropdownEvent::Select(key) = event {
                            form.event_id()
                                .set(parse_entity(key).map(|entity| entity.entity_id));
                        }
                    },
                ),
            ),
            line_field("原因", "这件事怎样改变了角色", form.reason()),
            buttons().children((
                quiet("取消", Msg::EditTrait(false)),
                primary("记录变化", Msg::SaveTrait),
            )),
        ),
    )
}

fn signed(value: f32) -> String {
    format!("{:+}", (value * 100.0).round() / 100.0)
}
