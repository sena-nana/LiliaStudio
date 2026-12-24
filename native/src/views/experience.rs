//! 档案里的经历：参与过的事件和它们带来的变化，按先后排成一句一行。
//! 事件的档案反过来写参与者和它带来的变化，变化在那里修改。

use std::sync::Arc;

use ameya_core::{
    domain::{
        relation::{EntityRef, EventSpan},
        state_change::{ChangeKind, StateChange},
    },
    services::{
        library::LibraryProjectSnapshot,
        timeline::{describe, sentence, Timeline},
    },
};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        rich::{RichSpanStyle, RichText},
        view::{column, computed, dynamic, each, select, when, IntoView, StorePath},
        Icons, LengthSpec, SearchDropdownEvent, SelectChanged, SelectOption,
    },
};

use super::{
    buttons, field, form_block, line, line_field, linked, links::link_input, object_picker,
    primary, quiet, reading_section, relations, tool, Msg,
};
use crate::{
    forms::ChangeFormStoreFields,
    ui::{entity_key, parse_entity, statement, title_of, Kind, Ui},
};

const DELETED: &str = "已删除的对象";

/// 一行对应一个事件，参与身份和各条变化接成一段话。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Moment {
    pub event: EntityRef,
    pub title: String,
    pub text: String,
}

/// 一个对象到 `as_of` 为止的经历。还没排时间的事件列在最后，只在看现在时出现。
pub fn moments(
    library: &LibraryProjectSnapshot,
    who: &EntityRef,
    as_of: Option<&str>,
) -> Vec<Moment> {
    let timeline = Timeline::new(library);
    let undated = library
        .events
        .iter()
        .filter(|event| event.undated && as_of.is_none());
    timeline
        .events()
        .iter()
        .copied()
        .filter(|event| timeline.has_happened(&event.id, as_of))
        .chain(undated)
        .filter_map(|event| {
            let text = part_in(library, &event.id, who)?;
            Some(Moment {
                event: Kind::Event.entity(&event.id),
                title: event.title.clone(),
                text: if event.undated {
                    format!("{text}还没排时间。")
                } else {
                    text
                },
            })
        })
        .collect()
}

/// 一个对象在一个事件里做了什么、变成什么样；与它无关时为空。
pub fn part_in(library: &LibraryProjectSnapshot, event: &str, who: &EntityRef) -> Option<String> {
    let here = library.references.iter().any(|item| {
        item.field == "location" && item.source.entity_id == event && item.target == *who
    });
    let mut parts: Vec<String> = here.then(|| "发生在这里".into()).into_iter().collect();
    let joined = library.participants.iter().find(|item| {
        item.event_id == event
            && item.entity_type == who.entity_type
            && item.entity_id == who.entity_id
    });
    let role = joined.map_or("", |item| item.role.trim());
    if !role.is_empty() {
        parts.push(format!("身份是{role}"));
    }
    for change in library.changes.iter().filter(|item| item.event_id == event) {
        if change.entity == *who {
            parts.push(sentence(change));
        } else if change.target.as_ref() == Some(who) {
            parts.push(describe(change, &name(library, &change.entity)));
        }
    }
    if parts.is_empty() {
        joined?;
        parts.push("参与其中".into());
    }
    Some(parts.into_iter().map(|part| format!("{part}。")).collect())
}

fn name(library: &LibraryProjectSnapshot, entity: &EntityRef) -> String {
    title_of(library, entity).unwrap_or_else(|| DELETED.into())
}

/// 已经在经历里出现的对象，不再列进“另有几处提到”。
pub fn others(ui: Ui, current: &EntityRef) -> Vec<EntityRef> {
    ui.library.with(|library| {
        if Kind::of(current) == Some(Kind::Event) {
            let people = participants(library, current).into_iter().map(|row| row.0);
            people
                .chain(
                    changes(library, current)
                        .into_iter()
                        .map(|change| change.entity),
                )
                .collect()
        } else {
            moments(library, current, None)
                .into_iter()
                .map(|moment| moment.event)
                .collect()
        }
    })
}

pub fn experience(ui: Ui) -> impl IntoView {
    dynamic(computed(move || ui.current()), move |current| {
        let current = current.clone()?;
        Some(if Kind::of(&current) == Some(Kind::Event) {
            (people(ui, current.clone()), aftermath(ui, current)).into_any()
        } else {
            timeline(ui, current).into_any()
        })
    })
}

fn timeline(ui: Ui, current: EntityRef) -> impl IntoView {
    let rows = computed(move || {
        let as_of = ui.as_of();
        ui.library
            .with(|library| moments(library, &current, as_of.as_deref()))
    });
    when(
        move || !rows.with(Vec::is_empty) || ui.change_open.get(),
        move || {
            reading_section(
                "经历",
                when(
                    move || ui.as_of().is_none(),
                    || tool(Icons::Add, "记录变化", Msg::EditChange(None)),
                ),
                (
                    each(rows, Moment::clone, |moment| {
                        let content = told(&moment.title, &moment.text);
                        line(moment.title, content, (), Msg::Open(moment.event))
                    }),
                    when(ui.change_open, move || change_form(ui)),
                ),
            )
        },
    )
}

/// 名称加粗，后面接一段话。
pub fn told(title: &str, text: &str) -> RichText {
    RichText::builder()
        .push(title, RichSpanStyle::new().weight(600))
        .plain(&format!("　{text}"))
        .build()
}

// ---- 事件 ----

fn participants(
    library: &LibraryProjectSnapshot,
    event: &EntityRef,
) -> Vec<(EntityRef, String, String)> {
    library
        .participants
        .iter()
        .filter(|item| item.event_id == event.entity_id)
        .map(|item| {
            let who = EntityRef {
                entity_type: item.entity_type.clone(),
                entity_id: item.entity_id.clone(),
            };
            let text = match item.role.trim() {
                "" => "参与其中。".into(),
                role => format!("身份是{role}。"),
            };
            let title = name(library, &who);
            (who, title, text)
        })
        .collect()
}

/// 属性展开时参与者在那里编辑，这里不重复列出。
fn people(ui: Ui, event: EntityRef) -> impl IntoView {
    let rows = computed(move || ui.library.with(|library| participants(library, &event)));
    when(
        move || !rows.with(Vec::is_empty) && !ui.details_open.get(),
        move || {
            reading_section(
                "参与者",
                (),
                each(rows, Clone::clone, |(who, title, text)| {
                    let content = told(&title, &text);
                    line(title, content, (), Msg::Open(who))
                }),
            )
        },
    )
}

fn changes(library: &LibraryProjectSnapshot, event: &EntityRef) -> Vec<StateChange> {
    let mut changes = library.changes.clone();
    changes.retain(|change| change.event_id == event.entity_id);
    changes
}

/// 从这个事件开始或到它为止的关系和规则。
fn turns(library: &LibraryProjectSnapshot, event: &EntityRef) -> Vec<(EntityRef, String, String)> {
    let moment = |span: &EventSpan| {
        let is = |id: &Option<String>| id.as_deref() == Some(&*event.entity_id);
        match (is(&span.start_event_id), is(&span.end_event_id)) {
            (true, _) => Some("从这时起"),
            (_, true) => Some("到这时为止"),
            _ => None,
        }
    };
    let relations = library.relations.iter().filter_map(|relation| {
        let source = name(library, &relation.source);
        let text = format!(
            "{}，{}",
            moment(&relation.span)?,
            relations::told(relation, &source, &name(library, &relation.target))
        );
        Some((relation.source.clone(), source, text))
    });
    let rules = library.axioms.iter().filter_map(|rule| {
        let title = statement(&rule.subject, &rule.predicate, &rule.object);
        let text = format!("{}，{title}。", moment(&rule.span)?);
        Some((Kind::Axiom.entity(&rule.id), title, text))
    });
    relations.chain(rules).collect()
}

fn aftermath(ui: Ui, event: EntityRef) -> impl IntoView {
    let rows = computed({
        let event = event.clone();
        move || {
            ui.library.with(|library| {
                changes(library, &event)
                    .into_iter()
                    .map(|change| {
                        let who = name(library, &change.entity);
                        (change, who)
                    })
                    .collect::<Vec<_>>()
            })
        }
    });
    let turns = computed(move || ui.library.with(|library| turns(library, &event)));
    let editing = computed(move || {
        ui.change_open
            .get()
            .then(|| ui.change.id().get())
            .filter(|id| !id.is_empty())
    });
    let creating = move || ui.change_open.get() && ui.change.id().with(String::is_empty);
    when(
        move || !rows.with(Vec::is_empty) || !turns.with(Vec::is_empty) || creating(),
        move || {
            reading_section(
                "带来的变化",
                tool(Icons::Add, "记录变化", Msg::EditChange(None)),
                (
                    each(rows, Clone::clone, move |(change, who)| {
                        let id = change.id.clone();
                        let text = format!("{}。", describe(&change, &who));
                        let tools = (
                            tool(
                                tabler::PENCIL,
                                "编辑变化",
                                Msg::EditChange(Some(id.clone())),
                            ),
                            tool(Icons::Close, "删除变化", Msg::DeleteChange(id.clone())),
                        );
                        column().css(css! { width: 100%; }).children((
                            line(
                                text.clone(),
                                linked(&text, &who),
                                tools,
                                Msg::Open(change.entity),
                            ),
                            when(
                                move || editing.with(|open| open.as_ref() == Some(&id)),
                                move || change_form(ui),
                            ),
                        ))
                    }),
                    each(turns, Clone::clone, |(owner, title, text)| {
                        let content = linked(&text, &title);
                        line(text, content, (), Msg::Open(owner))
                    }),
                    when(creating, move || change_form(ui)),
                ),
            )
        },
    )
}

// ---- 填写 ----

fn change_form(ui: Ui) -> impl IntoView {
    let form = ui.change;
    // 正在看的是事件时选“谁”，否则选“哪个事件”。
    let in_event = ui.current().and_then(|current| Kind::of(&current)) == Some(Kind::Event);
    let chosen = move || {
        if in_event {
            form.entity().get()
        } else {
            form.event().get().map(|id| Kind::Event.entity(&id))
        }
    };
    let subject = field(
        if in_event { "谁" } else { "事件" },
        object_picker(
            ui,
            if in_event {
                "选择角色或其他对象"
            } else {
                "选择事件"
            },
            move |kind, _| {
                if in_event {
                    matches!(kind, Kind::Character | Kind::Entry)
                } else {
                    kind == Kind::Event
                }
            },
            move || chosen().map(|entity| entity_key(&entity).into()),
        )
        .on(move |event: &SearchDropdownEvent| {
            let SearchDropdownEvent::Select(key) = event else {
                return;
            };
            if in_event {
                form.entity().set(parse_entity(key));
            } else {
                form.event()
                    .set(parse_entity(key).map(|entity| entity.entity_id));
            }
        }),
    );
    let kinds = select()
        .label(Some(Arc::from("变化")))
        .width(Some(LengthSpec::Fill))
        .options(|| {
            ChangeKind::ALL
                .iter()
                .enumerate()
                .map(|(index, kind)| SelectOption::new(index.to_string(), kind.label()))
                .collect::<Vec<_>>()
        })
        .value(move || {
            let kind = form.kind().get();
            let index = ChangeKind::ALL.iter().position(|item| *item == kind);
            index.map(|index| Arc::from(index.to_string()))
        })
        .on(move |event: &SelectChanged| {
            let index = event.value.parse::<usize>().ok();
            if let Some(kind) = index.and_then(|index| ChangeKind::ALL.get(index)) {
                form.kind().set(*kind);
                form.target().set(None);
            }
        });
    form_block(
        ui,
        (
            subject,
            field("变化", kinds),
            dynamic(computed(move || form.kind().get()), move |kind| {
                details(ui, *kind)
            }),
            line_field("怎么发生的", "可选，写一句经过", form.note()),
            buttons().children((
                quiet("取消", Msg::CloseChange),
                primary("保存变化", Msg::SaveChange),
            )),
        ),
    )
}

fn details(ui: Ui, kind: ChangeKind) -> nana_ui::runtime::view::AnyView {
    let form = ui.change;
    match kind {
        ChangeKind::Place => link_input(
            ui,
            "去了哪里",
            "地点的名称",
            &[Kind::Entry],
            form.value(),
            form.target(),
        )
        .into_any(),
        ChangeKind::Gained | ChangeKind::Lost => link_input(
            ui,
            if kind == ChangeKind::Gained {
                "得到什么"
            } else {
                "失去什么"
            },
            "物品的名称",
            &[Kind::Entry],
            form.value(),
            form.target(),
        )
        .into_any(),
        ChangeKind::Role => (
            link_input(
                ui,
                "在哪里任职",
                "可选，例如：守夜人",
                &[Kind::Entry],
                form.key(),
                form.target(),
            ),
            line_field("身份", "例如：代理指挥；不再任职时留空", form.value()),
        )
            .into_any(),
        ChangeKind::Condition => {
            line_field("变成什么状况", "例如：重伤、被停职、去世", form.value()).into_any()
        }
        ChangeKind::Learned => {
            line_field("得知什么", "例如：商会一直在囤粮", form.value()).into_any()
        }
        ChangeKind::Trait => (
            line_field("哪方面", "例如：对商会的信任", form.key()),
            line_field("变成什么样", "例如：不再相信商会的账目", form.value()),
        )
            .into_any(),
    }
}
