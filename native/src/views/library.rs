//! 资料：没有选中对象时是一类资料的清单，选中后是这个对象的档案。

use std::sync::Arc;

use ameya_core::domain::{object_ref::LINK_FIELDS, relation::EntityRef};
use nana_ui::{
    css,
    runtime::{
        view::{
            column, computed, dynamic, each, each_virtual, empty_state, group_block, number_input,
            row, select, settings_row, text_input, when, widget, AnyView, IntoView,
            NumberInputElExt, SettingsRowElExt, StorePath, Writable,
        },
        Activate, Icons, LengthSpec, SearchDropdownEvent, SelectChanged, SelectOption,
        SemanticColorRole, TextChanged,
    },
    theme::{SpacingStep, TypeRole},
};

use super::{
    captioned, dock, group, line_input, links::property_link, list_row, mentions, muted,
    object_picker, page_column, page_title, passage, primary, property, quiet, raised,
    text_property, titlebar, typed, Msg,
};
use crate::{
    forms::{
        AxiomFormStoreFields, CharacterFormStoreFields, EntryFormStoreFields, EventFormStoreFields,
        FormsStoreFields, ParticipantForm, ENTRY_STATUSES,
    },
    ui::{objects, parse_entity, send, title_of, Kind, ObjectRow, Selection, Ui},
};

/// 清单行的估算高度，实际高度由布局测量。
const ROW_HEIGHT: f32 = 36.0;

pub fn page(ui: Ui) -> impl IntoView {
    dynamic(ui.editor, move |editor| match editor {
        None => dynamic(ui.kind, move |kind| collection(ui, *kind)).into_any(),
        Some(editor) => object(ui, editor.kind).into_any(),
    })
    .grow()
}

// ---- 清单 ----

fn collection(ui: Ui, kind: Kind) -> impl IntoView {
    let all = computed(move || {
        ui.library.with(|library| {
            objects(library)
                .into_iter()
                .filter(|row| row.kind == kind)
                .collect::<Vec<ObjectRow>>()
        })
    });
    let rows = computed(move || {
        let filter = ui.filter.get().trim().to_lowercase();
        all.with(|rows| {
            rows.iter()
                .filter(|row| row.text.contains(&filter))
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let create = format!("新建{}", kind.label());
    let blank = move || all.with(Vec::is_empty);
    column().css(css! { width: 100%; height: 100%; }).children((
        when(blank, {
            let create = create.clone();
            move || {
                super::centered(
                    empty_state(format!("还没有{}", kind.label()))
                        .message(Some(Arc::from(purpose(kind))))
                        .icon(kind.icon())
                        .action(primary(create.clone(), Msg::New(kind))),
                )
            }
        }),
        when(
            move || !blank(),
            move || {
                page_column((
                    page_title(
                        kind.label(),
                        (
                            column().css(css! { width: 220px; }).children(line_input(
                                "筛选",
                                "筛选名称或内容",
                                ui.filter,
                            )),
                            primary(create.clone(), Msg::New(kind)),
                        ),
                    ),
                    when(
                        move || rows.with(Vec::is_empty),
                        || muted("没有匹配的对象，换个关键词试试。"),
                    ),
                    each_virtual(rows, ObjectRow::clone, ROW_HEIGHT, |object| {
                        list_row(object.title)
                            .note(object.note)
                            .detail(if object.links > 0 {
                                format!("{} 关联", object.links)
                            } else {
                                String::new()
                            })
                            .on_cx(send::<_, Activate>(Msg::Open(object.entity)))
                    })
                    .within_nearest_scroll()
                    .measured()
                    .gap_step(SpacingStep::Xxs),
                ))
            },
        )
        .grow(),
    ))
}

fn purpose(kind: Kind) -> &'static str {
    match kind {
        Kind::Entry => "词条记录地点、组织、物品和概念，是其他资料引用的基础。",
        Kind::Character => "角色记录动机、目标和恐惧，成长会随事件累计。",
        Kind::Event => "事件排进时间线，并把参与的角色连在一起。",
        Kind::Axiom => "规则写明世界里什么成立，审计据此检查冲突。",
    }
}

// ---- 档案 ----

fn object(ui: Ui, kind: Kind) -> impl IntoView {
    column().css(css! { width: 100%; height: 100%; }).children((
        page_column((
            page_title(move || titlebar::object_title(ui, kind), ()),
            profile(ui, kind),
            mentions::references(ui),
        ))
        .node_ref(ui.object_page),
        save_bar(ui),
    ))
}

fn save_bar(ui: Ui) -> impl IntoView {
    let dirty = computed(move || ui.dirty());
    let fresh = computed(move || {
        ui.selection
            .with(|selection| matches!(selection, Some(Selection::New(_))))
    });
    let label = move |new: &'static str, existing: &'static str| {
        move || if fresh.get() { new } else { existing }.to_string()
    };
    when(
        move || dirty.get() || fresh.get(),
        move || {
            dock(raised(
                row()
                    .css(css! { gap: theme(space-sm); align-items: center; width: 100%; padding: 0 0 0 theme(space-md); })
                    .children((
                        column()
                            .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                            .children(dynamic(ui.form_error, move |error| match error {
                                Some(error) => typed(
                                    error.clone(),
                                    TypeRole::Meta,
                                    SemanticColorRole::Danger,
                                ),
                                None => muted(label("尚未创建", "未保存")),
                            })),
                        quiet(label("取消", "撤销修改"), Msg::Revert),
                        primary(label("创建", "保存"), Msg::Save),
                    )),
            ))
        },
    )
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
    (
        group(
            "属性",
            (),
            (
                text_property("标题", "词条名称", form.title()),
                text_property("类型", "地点、组织、物品…", form.entry_type()),
                property("状态", entry_status(ui)),
                text_property("标签", "用逗号分隔", form.tags()),
            ),
        ),
        passage("摘要", "一两句话说明它是什么", 2, form.summary()),
        mentions::body(ui),
    )
        .into_any()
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
    (
        group(
            "属性",
            (),
            (
                text_property("姓名", "角色姓名", form.name()),
                property_link(
                    ui,
                    "所属势力",
                    &LINK_FIELDS[0],
                    form.faction(),
                    form.links(),
                ),
                text_property("别名", "用逗号分隔", form.aliases()),
                text_property("标签", "用逗号分隔", form.tags()),
            ),
        ),
        passage("简介", "这个角色是谁", 2, form.summary()),
        passage("动机", "为什么行动", 2, form.motivations()),
        passage("目标", "想得到什么", 2, form.goals()),
        passage("恐惧", "最怕失去什么", 2, form.fears()),
        passage("外貌", "让人记住的特征", 2, form.appearance()),
    )
        .into_any()
}

fn event(ui: Ui) -> AnyView {
    let form = ui.forms.event();
    (
        group(
            "属性",
            (),
            (
                text_property("标题", "发生了什么", form.title()),
                text_property("时间", "例如：北境历 312 年冬", form.time_label()),
                property_link(
                    ui,
                    "发生在哪里",
                    &LINK_FIELDS[1],
                    form.location(),
                    form.links(),
                ),
                text_property("开始", "可选", form.start_label()),
                text_property("结束", "可选", form.end_label()),
                number("时间线顺序", "数字越小越早", form.sort_key()),
                number("重要度", "1 到 5", form.importance()),
                text_property("标签", "用逗号分隔", form.tags()),
            ),
        ),
        participants(ui),
        passage("经过", "事件如何展开", 3, form.description()),
        passage("结果", "留下了什么影响", 2, form.outcome()),
    )
        .into_any()
}

/// 数值的取值范围写在名称旁的帮助里，行高不变。
fn number(label: &'static str, range: &'static str, value: impl Writable<f64>) -> impl IntoView {
    property(
        label,
        number_input()
            .label(Some(Arc::from(label)))
            .width(Some(LengthSpec::Fill))
            .model(value),
    )
    .hint(Some(Arc::from(range)))
    .hint_placement(|| Some(nana_ui::shell::HintPlacement::Help))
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
    let rows = move || {
        each(
            entities,
            |entity| entity.clone(),
            move |entity| {
                let name = entity.clone();
                let (read, write, gone) = (entity.clone(), entity.clone(), entity);
                let role = text_input()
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
                            if let Some(item) = items.iter_mut().find(|item| item.entity == write) {
                                item.role = value;
                            }
                        });
                    });
                settings_row(move || {
                    Arc::<str>::from(
                        ui.library
                            .with(|library| title_of(library, &name))
                            .unwrap_or_else(|| "已删除的对象".into()),
                    )
                })
                .control(
                    row()
                        .css(css! { width: 320px; gap: theme(space-xs); align-items: center; })
                        .children((
                            column()
                                .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                                .children(role),
                            widget(nana_ui::runtime::IconButton::tool(
                                Icons::Close,
                                "移除参与者",
                            ))
                            .on(move |_: &Activate| {
                                list.update(|items| items.retain(|item| item.entity != gone));
                            }),
                        )),
                )
            },
        )
    };
    let add = object_picker(
        ui,
        "添加参与者…",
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
    });
    captioned(
        move || format!("参与者 {}", entities.with(Vec::len)),
        (),
        column()
            .css(css! { gap: theme(space-sm); width: 100%; })
            .children((
                when(
                    move || entities.with(|items| !items.is_empty()),
                    move || group_block(rows()),
                ),
                add,
            )),
    )
}

fn axiom(ui: Ui) -> AnyView {
    let form = ui.forms.axiom();
    (
        group(
            "主张",
            (),
            (
                property_link(
                    ui,
                    "例如：法术",
                    &LINK_FIELDS[2],
                    form.subject(),
                    form.links(),
                ),
                text_property("谓语", "例如：消耗", form.predicate()),
                property_link(
                    ui,
                    "例如：施法者的记忆",
                    &LINK_FIELDS[3],
                    form.object(),
                    form.links(),
                ),
            ),
        ),
        passage(
            "自然语言描述",
            "用一句话说清这条规则",
            2,
            form.natural_language(),
        ),
        group(
            "适用范围",
            (),
            (
                text_property("适用时间", "留空表示始终成立", form.scope_time()),
                property_link(
                    ui,
                    "留空表示处处成立",
                    &LINK_FIELDS[4],
                    form.scope_location(),
                    form.links(),
                ),
                number("确定度", "0 到 1，低于 1 表示传闻或推测", form.certainty()),
                text_property("标签", "用逗号分隔", form.tags()),
            ),
        ),
    )
        .into_any()
}
