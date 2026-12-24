//! 档案里的关系：每条写成一句话，新增和编辑在原处展开。

use std::sync::Arc;

use ameya_core::{
    domain::relation::{EntityRef, EventSpan, Relation},
    services::{
        library::LibraryProjectSnapshot, relation_workspace::relation_type_presets,
        timeline::Timeline,
    },
};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            action_menu_item, column, computed, dynamic, each, group_block, row, segmented,
            segmented_option, settings_row, switch, when, widget, IntoView, SettingsRowElExt,
            StorePath,
        },
        ActionMenu, Activate, Icons, SearchDropdownEvent,
    },
};

use super::{
    captioned, event_field, field, form_block, line, line_field, line_input, linked, object_picker,
    primary, quiet, reading_section, row_action, tool, Msg,
};
use crate::{
    forms::RelationFormStoreFields,
    ui::{entity_key, parse_entity, title_of, Kind, Ui},
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LinkRow {
    relation: String,
    other: EntityRef,
    title: String,
    text: String,
}

fn links(ui: Ui, current: &EntityRef) -> Vec<LinkRow> {
    let as_of = ui.as_of();
    ui.library.with(|library| {
        let timeline = Timeline::new(library);
        let title =
            |entity: &EntityRef| title_of(library, entity).unwrap_or_else(|| "已删除的对象".into());
        library
            .relations
            .iter()
            .filter(|relation| as_of.is_none() || timeline.holds(&relation.span, as_of.as_deref()))
            .filter_map(|relation| {
                let other = other_end(relation, current)?;
                Some(LinkRow {
                    relation: relation.id.clone(),
                    other: other.clone(),
                    title: title(other),
                    text: format!(
                        "{}{}",
                        sentence(
                            relation,
                            &title(&relation.source),
                            &title(&relation.target),
                            &title(other),
                        ),
                        span(library, &relation.span)
                    ),
                })
            })
            .collect()
    })
}

fn other_end<'a>(relation: &'a Relation, current: &EntityRef) -> Option<&'a EntityRef> {
    if relation.source == *current {
        Some(&relation.target)
    } else {
        (relation.target == *current).then_some(&relation.source)
    }
}

/// 起止写成一句话，不限时为空。
fn span(library: &LibraryProjectSnapshot, span: &EventSpan) -> String {
    let [start, end] = [&span.start_event_id, &span.end_event_id].map(|id| {
        let title = title_of(library, &Kind::Event.entity(id.as_deref()?))?;
        Some(format!("「{title}」"))
    });
    match (start, end) {
        (Some(start), Some(end)) => format!("从{start}开始，到{end}为止。"),
        (Some(start), None) => format!("从{start}开始。"),
        (None, Some(end)) => format!("到{end}为止。"),
        (None, None) => String::new(),
    }
}

/// 不从某一端看，两端的名称都写出来。
pub fn told(relation: &Relation, source: &str, target: &str) -> String {
    let kind = &relation.relation_type;
    if relation.directed {
        format!("{source}{kind}{target}。")
    } else {
        format!("{source}与{target}是{kind}。")
    }
}

/// 作者写的说明已经点名对方时原样显示，否则套用固定句式。
fn sentence(relation: &Relation, source: &str, target: &str, other: &str) -> String {
    let note = relation.description.trim();
    if note.contains(other) {
        return note.into();
    }
    let kind = &relation.relation_type;
    let fact = if relation.directed {
        format!("{source}{kind}{target}")
    } else {
        format!("与{other}是{kind}")
    };
    match note.trim_end_matches('。') {
        "" => format!("{fact}。"),
        note => format!("{fact}，{note}。"),
    }
}

pub fn others(ui: Ui, current: &EntityRef) -> Vec<EntityRef> {
    links(ui, current)
        .into_iter()
        .map(|row| row.other)
        .collect()
}

pub fn relations(ui: Ui) -> impl IntoView {
    dynamic(computed(move || ui.current()), move |current| {
        current.clone().map(|current| list(ui, current))
    })
}

fn list(ui: Ui, current: EntityRef) -> impl IntoView {
    let rows = computed({
        let current = current.clone();
        move || links(ui, &current)
    });
    let editing = computed(move || {
        ui.relation_open
            .get()
            .then(|| ui.relation.id().get())
            .flatten()
    });
    let editable = move || ui.as_of().is_none();
    let creating = move || ui.relation_open.get() && ui.relation.id().with(Option::is_none);
    when(
        move || !rows.with(Vec::is_empty) || creating(),
        move || {
            let (for_rows, for_new) = (current.clone(), current.clone());
            reading_section(
                "关系",
                when(editable, || {
                    tool(Icons::Add, "添加关系", Msg::EditRelation(None))
                }),
                (
                    each(rows, LinkRow::clone, move |link| {
                        let id = link.relation.clone();
                        let current = for_rows.clone();
                        let tools = editable().then(|| {
                            (
                                tool(
                                    tabler::PENCIL,
                                    "编辑关系",
                                    Msg::EditRelation(Some(id.clone())),
                                ),
                                tool(Icons::Close, "删除关系", Msg::DeleteRelation(id.clone())),
                            )
                        });
                        let content = linked(&link.text, &link.title);
                        column().css(css! { width: 100%; }).children((
                            line(link.title, content, tools, Msg::Open(link.other)),
                            when(
                                move || editing.with(|open| open.as_ref() == Some(&id)),
                                move || relation_form(ui, current.clone()),
                            ),
                        ))
                    }),
                    when(creating, move || {
                        (
                            suggestions(ui, for_new.clone()),
                            relation_form(ui, for_new.clone()),
                        )
                    }),
                ),
            )
        },
    )
}

fn relation_form(ui: Ui, current: EntityRef) -> impl IntoView {
    let form = ui.relation;
    let current = entity_key(&current);
    let presets = widget(
        ActionMenu::new()
            .trigger_icon(Icons::ChevronDown, "常用类型")
            .alignment(nana_ui::runtime::PopoverAlignment::End),
    )
    .children(
        relation_type_presets()
            .into_iter()
            .map(|preset| {
                let (value, label) = (preset.to_string(), preset.to_string());
                action_menu_item(Arc::<str>::from(label.as_str()))
                    .active(move || form.relation_type().with(|current| *current == label))
                    .on(move |_: &Activate| form.relation_type().set(value.clone()))
            })
            .collect::<Vec<_>>(),
    );
    let direction = move |label: &'static str, outgoing: bool| {
        segmented_option(label)
            .selected(move || form.outgoing().get() == outgoing)
            .on_select(move || form.outgoing().set(outgoing))
    };
    let other = computed(move || {
        form.other()
            .with(|other| other.as_ref().map(entity_key).map(Arc::<str>::from))
    });
    form_block(
        ui,
        (
            field(
                "关联对象",
                object_picker(
                    ui,
                    "选择对象",
                    move |_, key| key != current,
                    move || other.get(),
                )
                .on(move |event: &SearchDropdownEvent| {
                    if let SearchDropdownEvent::Select(key) = event {
                        form.other().set(parse_entity(key));
                    }
                }),
            ),
            field(
                "关系类型",
                row()
                    .css(css! { gap: theme(space-xs); align-items: center; width: 100%; })
                    .children((
                        column()
                            .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                            .children(line_input(
                                "关系类型",
                                "例如：师徒、敌对、位于",
                                form.relation_type(),
                            )),
                        presets,
                    )),
            ),
            line_field("描述", "可选，说明这段关系", form.description()),
            row()
                .css(css! { gap: theme(space-md); width: 100%; })
                .children((
                    column()
                        .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                        .children(event_field(ui, "从哪个事件开始", "一直如此", form.start())),
                    column()
                        .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                        .children(event_field(ui, "到哪个事件为止", "没有结束", form.end())),
                )),
            settings_row("有方向").control(switch("").model(form.directed())),
            segmented()
                .label(Some(Arc::from("方向")))
                .children((
                    direction("由此指向对方", true),
                    direction("由对方指向此", false),
                ))
                .visible(move || form.directed().get()),
            super::buttons().children((
                quiet("取消", Msg::CloseRelation),
                primary("保存关系", Msg::SaveRelation),
            )),
        ),
    )
}

fn suggestions(ui: Ui, current: EntityRef) -> impl IntoView {
    let items = computed(move || {
        ui.suggestions.with(|items| {
            items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let other = if item.source == current {
                        &item.target
                    } else {
                        &item.source
                    };
                    let title = ui
                        .library
                        .with(|library| title_of(library, other))
                        .unwrap_or_default();
                    let reason = format!("{}，{}", item.relation_type, item.reason);
                    (index, title, reason)
                })
                .collect::<Vec<_>>()
        })
    });
    when(
        move || items.with(|items| !items.is_empty()),
        move || {
            captioned(
                "可能的关系",
                (),
                group_block(each(
                    items,
                    |item| item.clone(),
                    |(index, title, reason)| {
                        settings_row(Arc::<str>::from(title))
                            .hint(Some(Arc::from(reason)))
                            .control(row_action("采纳", Msg::AcceptSuggestion(index)))
                    },
                )),
            )
        },
    )
}
