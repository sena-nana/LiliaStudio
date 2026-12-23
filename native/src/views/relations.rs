//! 右侧面板里的关系：已有关系、就地编辑、可能的关系。

use std::sync::Arc;

use ameya_core::{
    domain::relation::EntityRef, services::relation_workspace::relation_type_presets,
};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            action_menu_item, column, computed, each, group_block, row, segmented,
            segmented_option, settings_row, switch, when, widget, IntoView, SettingsRowElExt,
            StorePath,
        },
        ActionMenu, Activate, Icons, SearchDropdownEvent,
    },
    theme::space,
};

use super::{
    action, captioned, field, form_block, line_field, line_input, list_row, muted, object_picker,
    primary, quiet, row_action, tool, Msg,
};
use crate::{
    forms::RelationFormStoreFields,
    ui::{entity_key, parse_entity, send, title_of, Kind, Ui},
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LinkRow {
    relation: Option<String>,
    other: EntityRef,
    title: String,
    label: String,
    note: String,
}

/// 当前对象的显式关系，加上事件参与关系；后者在事件档案里编辑。
pub fn links(ui: Ui, current: &EntityRef) -> Vec<LinkRow> {
    ui.library.with(|library| {
        let title =
            |entity: &EntityRef| title_of(library, entity).unwrap_or_else(|| "已删除的对象".into());
        let mut rows: Vec<LinkRow> = library
            .relations
            .iter()
            .filter_map(|relation| {
                let (other, arrow) = if relation.source == *current {
                    (&relation.target, "→")
                } else if relation.target == *current {
                    (&relation.source, "←")
                } else {
                    return None;
                };
                let arrow = if relation.directed { arrow } else { "—" };
                Some(LinkRow {
                    relation: Some(relation.id.clone()),
                    other: other.clone(),
                    title: title(other),
                    label: format!("{} {arrow}", relation.relation_type),
                    note: relation.description.clone(),
                })
            })
            .collect();
        for item in &library.participants {
            let who = EntityRef {
                entity_type: item.entity_type.clone(),
                entity_id: item.entity_id.clone(),
            };
            let event = Kind::Event.entity(&item.event_id);
            let (other, label) = if who == *current {
                (event, "参与 →")
            } else if event == *current {
                (who, "参与者 ←")
            } else {
                continue;
            };
            rows.push(LinkRow {
                relation: None,
                title: title(&other),
                other,
                label: label.into(),
                note: item.role.clone(),
            });
        }
        rows
    })
}

pub fn relations(ui: Ui, current: EntityRef) -> impl IntoView {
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
    let creating = move || ui.relation_open.get() && ui.relation.id().with(Option::is_none);
    let (for_rows, for_new) = (current.clone(), current.clone());
    let list = each(rows, LinkRow::clone, move |link| {
        let tools = link.relation.clone().map(|id| {
            (
                tool(
                    tabler::PENCIL,
                    "编辑关系",
                    Msg::EditRelation(Some(id.clone())),
                ),
                tool(Icons::Close, "删除关系", Msg::DeleteRelation(id)),
            )
        });
        let id = link.relation.clone();
        let current = for_rows.clone();
        let note = [link.label, link.note]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        column()
            .css(css! { width: 100%; gap: theme(space-xs); })
            .children((
                list_row(link.title)
                    .tools(row().css(css! { gap: theme(space-xxs); }).children(tools))
                    .note(note)
                    .on_cx(send::<_, Activate>(Msg::Open(link.other))),
                when(
                    move || id.is_some() && editing.with(|open| *open == id),
                    move || relation_form(ui, current.clone()),
                ),
            ))
    })
    .gap(space::XXS);
    (
        column()
            .css(css! { gap: theme(space-sm); width: 100%; })
            .children((
                when(
                    move || rows.with(Vec::is_empty) && !creating(),
                    || {
                        row()
                            .css(css! { padding: 0 theme(space-xl); width: 100%; })
                            .children(muted("还没有关系。连起来之后，图谱和审计才能发挥作用。"))
                    },
                ),
                list,
                when(creating, move || relation_form(ui, for_new.clone())),
                action("添加关系", Msg::EditRelation(None))
                    .css(css! { width: 100%; })
                    .visible(move || !creating()),
            )),
        suggestions(ui, current),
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
    form_block((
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
    ))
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
                    let reason = format!("{} · {}", item.relation_type, item.reason);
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
