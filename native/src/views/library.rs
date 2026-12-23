use std::sync::Arc;

use ameya_core::{
    domain::{character_trait_delta::CharacterTraitDeltaRecord, relation::EntityRef},
    services::relation_workspace::relation_type_presets,
};
use nana_ui::{
    code_editor::{RichTextEditor, RichTextEditorEvent},
    css,
    runtime::{
        view::{
            chip, column, computed, dynamic, each, empty_state, icon_button, list_item,
            number_input, row, segmented, segmented_option, select, status_badge, switch,
            text_input, when, widget, AnyView, ChipElExt, IntoView, NumberInputElExt, StorePath,
        },
        Activate, Icons, LengthSpec, SearchDropdownEvent, SelectChanged, SelectOption, StatusTone,
        TextChanged,
    },
};

use super::{
    action, area_field, body, field, heading, is, line_field, line_input, muted, object_picker,
    pair, primary, quiet, scroll, section, Msg,
};
use crate::{
    forms::{
        AxiomFormStoreFields, CharacterFormStoreFields, EntryFormStoreFields, EventFormStoreFields,
        FormsStoreFields, ParticipantForm, RelationFormStoreFields, TraitFormStoreFields,
        ENTRY_STATUSES,
    },
    ui::{
        entity_key, objects, parse_entity, send, title_of, DetailTab, Kind, ObjectRow, Selection,
        Ui,
    },
};

pub fn page(ui: Ui) -> impl IntoView {
    row()
        .css(css! { width: 100%; height: 100%; flex-grow: 1; min-height: 0; })
        .children((list_pane(ui), detail_pane(ui)))
}

// ---- 对象列表 ----

fn list_pane(ui: Ui) -> impl IntoView {
    let rows = computed(move || {
        let (kind, filter) = (ui.kind.get(), ui.filter.get().trim().to_lowercase());
        ui.library.with(|library| {
            objects(library)
                .into_iter()
                .filter(|row| row.kind == kind && row.text.contains(&filter))
                .collect::<Vec<ObjectRow>>()
        })
    });
    let list = nana_ui::runtime::view::each_virtual(
        rows,
        |row: &ObjectRow| row.clone(),
        38.0,
        move |object| {
            let entity = object.entity.clone();
            list_item(object.title.clone())
                .note(object.note.clone())
                .detail(if object.links > 0 {
                    format!("{} 关联", object.links)
                } else {
                    String::new()
                })
                .selected(move || {
                    ui.selection.with(|selection| {
                        selection.as_ref().and_then(Selection::entity) == Some(&entity)
                    })
                })
                .on_cx(send::<_, Activate>(Msg::Open(object.entity)))
        },
    )
    .grow();
    let empty = computed(move || rows.with(Vec::is_empty).then(|| ui.kind.get()));
    column()
        .css(css! {
            width: 288px; flex-shrink: 0; height: 100%;
            border-right: 1px solid var(--nana-border-soft);
        })
        .children((
            row()
                .css(css! {
                    align-items: center; justify-content: space-between; gap: 8px;
                    height: 48px; padding: 0 8px 0 16px; width: 100%; flex-shrink: 0;
                })
                .children((
                    heading(move || {
                        format!("{} {}", ui.kind.get().label(), rows.with(Vec::len))
                    }),
                    dynamic(ui.kind, |kind| {
                        icon_button(Icons::Add, Arc::<str>::from(format!("新建{}", kind.label())))
                            .on_cx(send::<_, Activate>(Msg::New(*kind)))
                    }),
                )),
            row()
                .css(css! { padding: 0 12px 8px 12px; width: 100%; flex-shrink: 0; })
                .children(line_input("筛选", "筛选名称或内容", ui.filter)),
            dynamic(empty, move |kind: &Option<Kind>| match kind {
                None => ().into_any(),
                Some(_) if !ui.filter.get_untracked().trim().is_empty() => column()
                    .css(css! { padding: 24px 16px; width: 100%; })
                    .children(muted("没有匹配的对象，换个关键词试试。"))
                    .into_any(),
                Some(kind) => column()
                    .css(css! { padding: 24px 16px; gap: 12px; width: 100%; align-items: flex-start; })
                    .children((
                        muted(format!("还没有{}。", kind.label())),
                        action(format!("新建{}", kind.label()), Msg::New(*kind)),
                    ))
                    .into_any(),
            }),
            column()
                .css(css! { flex-grow: 1; min-height: 0; width: 100%; padding: 0 8px 8px 8px; })
                .children(list),
        ))
}

// ---- 对象详情 ----

fn detail_pane(ui: Ui) -> impl IntoView {
    column()
        .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; height: 100%; })
        .children(
            dynamic(ui.editor, move |editor| match editor {
                None => super::centered(
                    empty_state("选择一个对象")
                        .message(Some(Arc::from(
                            "从左侧列表打开，或按 Ctrl K 在整个项目里查找。",
                        )))
                        .icon(Icons::File),
                ),
                Some(editor) => detail(ui, editor.kind).into_any(),
            })
            .grow(),
        )
}

fn detail(ui: Ui, kind: Kind) -> impl IntoView {
    let stored = computed(move || {
        ui.selection
            .with(|selection| selection.as_ref().and_then(Selection::entity).cloned())
    });
    let tools = dynamic(stored, move |entity: &Option<EntityRef>| match entity {
        None => ().into_any(),
        Some(entity) => row()
            .css(css! { gap: 4px; align-items: center; })
            .children((
                quiet("图谱", Msg::ShowInGraph(entity.clone())),
                quiet("问助手", Msg::AskAbout(entity.clone())),
                quiet("删除", Msg::Delete),
            ))
            .into_any(),
    });
    let title = move || {
        let title = ui.editing_title();
        if title.trim().is_empty() {
            format!("未命名{}", kind.label())
        } else {
            title
        }
    };
    column().css(css! { width: 100%; height: 100%; }).children((
        super::page_header(title, tools),
        when(
            move || stored.with(Option::is_some),
            move || {
                row()
                    .css(css! { padding: 12px 24px 0 24px; width: 100%; flex-shrink: 0; })
                    .children(tabs(ui, kind))
            },
        ),
        scroll(
            column()
                .css(css! { padding: 16px 24px 24px 24px; width: 100%; max-width: 760px; })
                .children(dynamic(ui.detail_tab, move |tab| match tab {
                    DetailTab::Profile => profile(ui, kind),
                    DetailTab::Relations => relations(ui).into_any(),
                    DetailTab::Growth => growth(ui).into_any(),
                })),
        ),
        footer(ui),
    ))
}

fn tabs(ui: Ui, kind: Kind) -> impl IntoView {
    let option = move |label: &'static str, tab: DetailTab| {
        segmented_option(label)
            .selected(is(ui.detail_tab, tab))
            .on_select(move || ui.detail_tab.set(tab))
    };
    let mut options = vec![
        option("档案", DetailTab::Profile),
        option("关系", DetailTab::Relations),
    ];
    if kind == Kind::Character {
        options.push(option("成长", DetailTab::Growth));
    }
    segmented().label(Some(Arc::from("详情"))).children(options)
}

fn footer(ui: Ui) -> impl IntoView {
    let dirty = computed(move || ui.dirty());
    let fresh = computed(move || {
        ui.selection
            .with(|selection| matches!(selection, Some(Selection::New(_))))
    });
    when(
        move || dirty.get() || fresh.get(),
        move || {
            row()
                .css(css! {
                    align-items: center; gap: 8px; width: 100%; height: 52px; flex-shrink: 0;
                    padding: 0 16px 0 24px; border-top: 1px solid var(--nana-border-soft);
                })
                .children((
                    column()
                        .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                        .children(dynamic(ui.form_error, move |error| match error {
                            Some(error) => status_badge(Arc::<str>::from(error.as_str()))
                                .tone(StatusTone::Danger)
                                .into_any(),
                            None => muted(move || {
                                if fresh.get() {
                                    "尚未创建"
                                } else {
                                    "未保存"
                                }
                                .to_string()
                            })
                            .into_any(),
                        })),
                    quiet(
                        move || {
                            if fresh.get() {
                                "取消"
                            } else {
                                "撤销修改"
                            }
                            .to_string()
                        },
                        Msg::Revert,
                    ),
                    primary(
                        move || if fresh.get() { "创建" } else { "保存" }.to_string(),
                        Msg::Save,
                    ),
                ))
        },
    )
}

fn stack(children: impl IntoView) -> AnyView {
    column()
        .css(css! { gap: 14px; width: 100%; })
        .children(children)
        .into_any()
}

fn profile(ui: Ui, kind: Kind) -> AnyView {
    match kind {
        Kind::Entry => entry(ui),
        Kind::Character => character(ui),
        Kind::Event => event(ui),
        Kind::Axiom => axiom(ui),
    }
}

fn entry(ui: Ui) -> AnyView {
    let form = ui.forms.entry();
    let content = form.body();
    stack((
        line_field("标题", "词条名称", form.title()),
        pair(
            line_field("类型", "地点、组织、物品…", form.entry_type()),
            field("状态", entry_status(ui)),
        ),
        line_field("标签", "用逗号分隔", form.tags()),
        area_field("摘要", "一两句话说明它是什么", 68.0, form.summary()),
        field(
            "正文",
            column()
                .css(css! {
                    width: 100%; height: 320px; border: 1px solid var(--nana-border);
                    border-radius: 6px; padding: 8px 10px;
                })
                .children(
                    widget(RichTextEditor::new(content.get_untracked()).style(super::filled())).on(
                        move |event: &RichTextEditorEvent| {
                            if let RichTextEditorEvent::Changed(value) = event {
                                content.set(value.clone());
                            }
                        },
                    ),
                ),
        ),
    ))
}

fn entry_status(ui: Ui) -> impl IntoView {
    let status = ui.forms.entry().status();
    select()
        .label(Some(Arc::from("状态")))
        .width(Some(LengthSpec::Fill))
        .options(move || {
            let mut options: Vec<_> = ENTRY_STATUSES
                .iter()
                .map(|(value, label)| SelectOption::new(*value, *label))
                .collect();
            // 旧数据里的自定义状态照原样保留。
            status.with(|value| {
                if ENTRY_STATUSES.iter().all(|(known, _)| known != value) {
                    options.push(SelectOption::new(value.clone(), value.clone()));
                }
            });
            options
        })
        .value(move || Some(Arc::from(status.get())))
        .on(move |event: &SelectChanged| status.set(event.value.to_string()))
}

fn character(ui: Ui) -> AnyView {
    let form = ui.forms.character();
    stack((
        pair(
            line_field("姓名", "角色姓名", form.name()),
            line_field("阵营", "所属势力", form.faction()),
        ),
        pair(
            line_field("别名", "用逗号分隔", form.aliases()),
            line_field("标签", "用逗号分隔", form.tags()),
        ),
        area_field("简介", "这个角色是谁", 84.0, form.summary()),
        area_field("动机", "为什么行动", 68.0, form.motivations()),
        area_field("目标", "想得到什么", 68.0, form.goals()),
        area_field("恐惧", "最怕失去什么", 68.0, form.fears()),
        area_field("外貌", "让人记住的特征", 68.0, form.appearance()),
    ))
}

fn event(ui: Ui) -> AnyView {
    let form = ui.forms.event();
    stack((
        line_field("标题", "发生了什么", form.title()),
        pair(
            line_field("时间", "例如：北境历 312 年冬", form.time_label()),
            line_field("地点", "发生在哪里", form.location()),
        ),
        pair(
            line_field("开始", "可选", form.start_label()),
            line_field("结束", "可选", form.end_label()),
        ),
        pair(
            field(
                "时间线顺序",
                number_input()
                    .label(Some(Arc::from("时间线顺序")))
                    .model(form.sort_key()),
            )
            .hint("数字越小越早"),
            field(
                "重要度",
                number_input()
                    .label(Some(Arc::from("重要度")))
                    .model(form.importance()),
            )
            .hint("1 到 5"),
        ),
        area_field("经过", "事件如何展开", 96.0, form.description()),
        area_field("结果", "留下了什么影响", 68.0, form.outcome()),
        participants(ui),
        line_field("标签", "用逗号分隔", form.tags()),
    ))
}

fn participants(ui: Ui) -> impl IntoView {
    let list = ui.forms.event().participants();
    let entities = computed(move || {
        list.with(|items| {
            items
                .iter()
                .map(|item| item.entity.clone())
                .collect::<Vec<EntityRef>>()
        })
    });
    let rows = each(
        entities,
        |entity| entity.clone(),
        move |entity| {
            let name = entity.clone();
            let (read, write, gone) = (entity.clone(), entity.clone(), entity);
            row()
                .css(css! { align-items: center; gap: 8px; width: 100%; })
                .children((
                    column()
                        .css(css! { width: 180px; flex-shrink: 0; })
                        .children(body(move || {
                            ui.library
                                .with(|library| title_of(library, &name))
                                .unwrap_or_else(|| "已删除的对象".into())
                        })),
                    text_input()
                        .label(Some(Arc::from("参与身份")))
                        .placeholder("身份，例如：守军统帅")
                        .width(Some(LengthSpec::Fill))
                        .value(move || {
                            list.with(|items| {
                                items
                                    .iter()
                                    .find(|item| item.entity == read)
                                    .map(|item| item.role.clone())
                                    .unwrap_or_default()
                            })
                        })
                        .on(move |event: &TextChanged| {
                            let value = event.value.to_string();
                            list.update(|items| {
                                if let Some(item) =
                                    items.iter_mut().find(|item| item.entity == write)
                                {
                                    item.role = value;
                                }
                            });
                        }),
                    icon_button(Icons::Close, "移除参与者").on(move |_: &Activate| {
                        list.update(|items| items.retain(|item| item.entity != gone));
                    }),
                ))
        },
    )
    .gap(6);
    field(
        "参与者",
        column().css(css! { gap: 8px; width: 100%; }).children((
            rows,
            object_picker(
                ui,
                "添加参与者",
                |kind, _| matches!(kind, Kind::Character | Kind::Entry),
                || None,
            )
            .on(move |event: &SearchDropdownEvent| {
                let SearchDropdownEvent::Select(key) = event else {
                    return;
                };
                if let Some(entity) = parse_entity(key) {
                    list.update(|items| {
                        if items.iter().all(|item| item.entity != entity) {
                            items.push(ParticipantForm {
                                entity,
                                role: String::new(),
                            });
                        }
                    });
                }
            }),
        )),
    )
}

fn axiom(ui: Ui) -> AnyView {
    let form = ui.forms.axiom();
    stack((
        pair(
            line_field("主语", "例如：法术", form.subject()),
            line_field("谓语", "例如：消耗", form.predicate()),
        ),
        line_field("宾语", "例如：施法者的记忆", form.object()),
        area_field(
            "自然语言描述",
            "用一句话说清这条规则",
            84.0,
            form.natural_language(),
        ),
        pair(
            line_field("适用时间", "留空表示始终成立", form.scope_time()),
            line_field("适用地点", "留空表示处处成立", form.scope_location()),
        ),
        pair(
            field(
                "确定度",
                number_input()
                    .label(Some(Arc::from("确定度")))
                    .model(form.certainty()),
            )
            .hint("0 到 1，低于 1 表示传闻或推测"),
            line_field("标签", "用逗号分隔", form.tags()),
        ),
    ))
}

// ---- 关系 ----

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LinkRow {
    relation: Option<String>,
    other: EntityRef,
    title: String,
    label: String,
    note: String,
}

/// 当前对象的显式关系，加上事件参与关系；后者在事件档案里编辑。
fn links(ui: Ui, current: &EntityRef) -> Vec<LinkRow> {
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

fn relations(ui: Ui) -> impl IntoView {
    let current = computed(move || {
        ui.selection
            .with(|selection| selection.as_ref().and_then(Selection::entity).cloned())
    });
    let rows = computed(move || {
        current
            .get()
            .map(|current| links(ui, &current))
            .unwrap_or_default()
    });
    let list = each(
        rows,
        |row: &LinkRow| row.clone(),
        |link| {
            let edit = link.relation.clone().map(|id| {
                row().css(css! { gap: 2px; }).children((
                    icon_button(Icons::More, "编辑关系")
                        .on_cx(send::<_, Activate>(Msg::EditRelation(Some(id.clone())))),
                    icon_button(Icons::Close, "删除关系")
                        .on_cx(send::<_, Activate>(Msg::DeleteRelation(id))),
                ))
            });
            row()
                .css(css! {
                    align-items: center; gap: 12px; width: 100%; min-height: 40px;
                    border-bottom: 1px solid var(--nana-border-soft);
                })
                .children((
                    column()
                        .css(css! { width: 120px; flex-shrink: 0; })
                        .children(muted(link.label)),
                    quiet(link.title, Msg::Open(link.other)),
                    column()
                        .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                        .children(muted(link.note)),
                    edit,
                ))
        },
    );
    column().css(css! { gap: 16px; width: 100%; }).children((
        row()
            .css(css! { align-items: center; justify-content: space-between; width: 100%; })
            .children((
                section(move || format!("关系 {}", rows.with(Vec::len))),
                action("添加关系", Msg::EditRelation(None))
                    .visible(move || !ui.relation_open.get()),
            )),
        when(
            move || ui.relation_open.get(),
            move || relation_form(ui, current),
        ),
        when(
            move || rows.with(Vec::is_empty) && !ui.relation_open.get(),
            || muted("还没有关系。把它和其他对象连起来，图谱和审计才能发挥作用。"),
        ),
        list,
        suggestions(ui),
    ))
}

fn relation_form(
    ui: Ui,
    current: nana_ui::runtime::view::Computed<Option<EntityRef>>,
) -> impl IntoView {
    let form = ui.relation;
    let presets: Vec<_> = relation_type_presets()
        .into_iter()
        .map(|preset| {
            let (value, label) = (preset.to_string(), preset.to_string());
            chip(Arc::<str>::from(label.as_str()))
                .selected(move || form.relation_type().with(|current| *current == label))
                .on(move |_: &Activate| form.relation_type().set(value.clone()))
        })
        .collect();
    let direction = move |label: &'static str, outgoing: bool| {
        segmented_option(label)
            .selected(move || form.outgoing().get() == outgoing)
            .on_select(move || form.outgoing().set(outgoing))
    };
    column()
        .css(css! {
            gap: 12px; width: 100%; padding: 14px;
            background: var(--nana-subtle); border-radius: 8px;
        })
        .children((
            field(
                "关联对象",
                object_picker(
                    ui,
                    "选择对象",
                    move |_, key| {
                        current.with(|current| {
                            current.as_ref().map(entity_key).as_deref() != Some(key)
                        })
                    },
                    move || {
                        form.other()
                            .with(|other| other.as_ref().map(entity_key).map(Into::into))
                    },
                )
                .on(move |event: &SearchDropdownEvent| {
                    if let SearchDropdownEvent::Select(key) = event {
                        form.other().set(parse_entity(key));
                    }
                }),
            ),
            line_field("关系类型", "例如：师徒、敌对、位于", form.relation_type()),
            row()
                .css(css! { gap: 6px; flex-wrap: wrap; width: 100%; })
                .children(presets),
            line_field("描述", "可选，说明这段关系", form.description()),
            row()
                .css(css! { gap: 16px; align-items: center; width: 100%; })
                .children((
                    switch("有方向").model(form.directed()),
                    segmented()
                        .label(Some(Arc::from("方向")))
                        .children((
                            direction("由此指向对方", true),
                            direction("由对方指向此", false),
                        ))
                        .visible(move || form.directed().get()),
                )),
            row()
                .css(css! { gap: 8px; justify-content: flex-end; width: 100%; })
                .children((
                    quiet("取消", Msg::CloseRelation),
                    primary("保存关系", Msg::SaveRelation),
                )),
        ))
}

fn suggestions(ui: Ui) -> impl IntoView {
    let items = computed(move || {
        ui.suggestions.with(|items| {
            items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let title = |entity: &EntityRef| {
                        ui.library
                            .with(|library| title_of(library, entity))
                            .unwrap_or_default()
                    };
                    (
                        index,
                        format!(
                            "{} {} {}",
                            title(&item.source),
                            item.relation_type,
                            title(&item.target)
                        ),
                        item.reason.clone(),
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    when(
        move || items.with(|items| !items.is_empty()),
        move || {
            column().css(css! { gap: 4px; width: 100%; }).children((
                section("可能的关系"),
                each(
                    items,
                    |item| item.clone(),
                    |(index, title, reason)| {
                        row()
                            .css(css! { align-items: center; gap: 12px; width: 100%; min-height: 44px; })
                            .children((
                                column()
                                    .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; gap: 2px; })
                                    .children((body(title), muted(reason))),
                                action("采纳", Msg::AcceptSuggestion(index)),
                            ))
                    },
                ),
            ))
        },
    )
}

// ---- 成长 ----

fn growth(ui: Ui) -> impl IntoView {
    let id = computed(move || {
        ui.selection.with(|selection| {
            selection
                .as_ref()
                .and_then(Selection::entity)
                .map(|entity| entity.entity_id.clone())
        })
    });
    let state = computed(move || {
        let id = id.get().unwrap_or_default();
        ui.library.with(|library| {
            library
                .growth
                .states
                .get(&id)
                .map(|state| {
                    state
                        .values
                        .iter()
                        .map(|(name, value)| (name.clone(), signed(*value)))
                        .collect::<Vec<(String, String)>>()
                })
                .unwrap_or_default()
        })
    });
    let records = computed(move || {
        let id = id.get().unwrap_or_default();
        ui.library.with(|library| {
            library
                .growth
                .records
                .iter()
                .filter(|record| record.character_id == id)
                .cloned()
                .collect::<Vec<CharacterTraitDeltaRecord>>()
        })
    });
    column().css(css! { gap: 16px; width: 100%; }).children((
        section("当前特质"),
        when(
            move || state.with(Vec::is_empty),
            || muted("还没有特质变化。记录事件如何改变角色，这里会累计出当前状态。"),
        ),
        each(
            state,
            |item| item.clone(),
            |(name, value)| {
                row()
                    .css(css! { justify-content: space-between; width: 100%; min-height: 28px; align-items: center; })
                    .children((body(name), body(value)))
            },
        ),
        trait_form(ui),
        when(move || records.with(|items| !items.is_empty()), || section("变化记录")),
        each(
            records,
            |record| (record.id.clone(), record.updated_at.clone()),
            move |record| {
                let event = Kind::Event.entity(&record.source_event_id);
                let source = event.clone();
                row()
                    .css(css! {
                        align-items: center; gap: 12px; width: 100%; min-height: 40px;
                        border-bottom: 1px solid var(--nana-border-soft);
                    })
                    .children((
                        column()
                            .css(css! { width: 140px; flex-shrink: 0; })
                            .children(body(format!(
                                "{} {}",
                                record.trait_name,
                                signed(record.delta)
                            ))),
                        dynamic(
                            computed(move || {
                                ui.library
                                    .with(|library| title_of(library, &source))
                                    .unwrap_or_else(|| "已删除的事件".into())
                            }),
                            move |title: &String| quiet(title.clone(), Msg::Open(event.clone())),
                        ),
                        column()
                            .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                            .children(muted(record.reason)),
                        icon_button(Icons::Close, "删除成长记录")
                            .on_cx(send::<_, Activate>(Msg::DeleteTrait(record.id))),
                    ))
            },
        ),
    ))
}

fn trait_form(ui: Ui) -> impl IntoView {
    let form = ui.trait_form;
    let chosen = move || {
        form.event_id().with(|id| {
            id.as_ref()
                .map(|id| entity_key(&Kind::Event.entity(id)).into())
        })
    };
    column()
        .css(css! {
            gap: 12px; width: 100%; padding: 14px;
            background: var(--nana-subtle); border-radius: 8px;
        })
        .children((
            pair(
                line_field("特质", "例如：勇气", form.trait_name()),
                field(
                    "变化",
                    number_input()
                        .label(Some(Arc::from("变化")))
                        .model(form.delta()),
                ),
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
            row()
                .css(css! { justify-content: flex-end; width: 100%; })
                .children(action("记录变化", Msg::SaveTrait)),
        ))
}

fn signed(value: f32) -> String {
    format!("{:+}", (value * 100.0).round() / 100.0)
}
