//! 对象的档案：平时连续阅读，点哪里改哪里，离开即保存。

use std::{collections::HashMap, sync::Arc};

use ameya_core::domain::{
    axiom::{is_rumor, RUMOR},
    object_ref::LINK_FIELDS,
    relation::EntityRef,
};
use nana_ui::{
    code_editor::{RichTextEditor, RichTextEditorEvent},
    css,
    platform::KeyInput,
    runtime::{
        view::{
            column, computed, dynamic, each, group_block, node_ref, number_input, on_mount, row,
            select, settings_row, text_input, when, widget, AnyView, El, IntoView, NodeRef,
            NumberInputElExt, SettingsRowElExt, StorePath, Writable,
        },
        Activate, Entity, FocusWithinChanged, Icons, LengthSpec, ListItem, NodeStyle,
        SearchDropdownEvent, SelectChanged, SelectOption, SemanticColorRole, SettingsRow, Stack,
        Text, TextChanged,
    },
    theme::{TextWeight, TypeRole},
};

use super::{
    captioned, experience, line_input, links::property_link, mentions, object_picker, property,
    reading_column, relations, typed, untitled, Msg, TITLE_LINE,
};
use crate::{
    forms::{
        AxiomFormStoreFields, CharacterFormStoreFields, EntryFormStoreFields, EventFormStoreFields,
        Forms, FormsStoreFields, ParticipantForm, ENTRY_STATUSES,
    },
    ui::{parse_entity, send, title_of, EditorKey, Kind, Ui, Writing, TITLE},
};

pub fn page(ui: Ui, kind: Kind) -> impl IntoView {
    reading_column((
        heading(ui, kind),
        when(ui.details_open, move || {
            column()
                .css(css! { width: 100%; padding: theme(space-md) theme(space-sm); gap: theme(space-page-tight); })
                .children(details(ui, kind))
        }),
        each(ui.passages, |name| *name, move |name| passage(ui, kind, name)),
        relations::relations(ui),
        experience::experience(ui),
        mentions::references(ui),
    ))
    .node_ref(ui.object_page)
}

/// 焦点进入时记下写之前的内容，离开时保存。
pub fn writing(ui: Ui, field: &'static str, content: impl IntoView) -> El<Stack, impl IntoView> {
    column()
        .css(css! { width: 100%; })
        .on_cx(move |_, event: &FocusWithinChanged, cx| {
            if event.focused {
                ui.form_error.set(None);
                ui.entering.set(true);
                ui.writing.set(Some(Writing {
                    field,
                    before: ui.forms.get_untracked(),
                }));
            } else {
                ui.writing.update(|writing| {
                    if writing
                        .as_ref()
                        .is_some_and(|writing| writing.field == field)
                    {
                        *writing = None;
                    }
                });
                cx.dispatch_program_all(Msg::Written(field));
            }
        })
        .children(content)
}

// ---- 名称和现状 ----

fn heading(ui: Ui, kind: Kind) -> impl IntoView {
    let state = computed(move || {
        let current = ui.current();
        ui.forms.with(|forms| {
            ui.disputes
                .with(|disputes| state(forms, kind, disputed(disputes, current.as_ref())))
        })
    });
    column()
        .css(css! { width: 100%; padding: 0 theme(space-xxxl); gap: theme(space-md); align-items: flex-start; })
        .children((
            match kind {
                Kind::Axiom => rule_title(ui).into_any(),
                Kind::Entry => title_input(ui, ui.forms.entry().title()),
                Kind::Character => title_input(ui, ui.forms.character().name()),
                Kind::Event => title_input(ui, ui.forms.event().title()),
            },
            dynamic(ui.form_error, |error| {
                error.clone().map(|error| {
                    typed(error, TypeRole::Meta, SemanticColorRole::Danger)
                })
            }),
            dynamic(state, move |state| {
                (!state.is_empty()).then(|| {
                    details_opener(
                        state.clone(),
                        typed(state.clone(), TypeRole::CardTitle, SemanticColorRole::Muted),
                    )
                })
            }),
        ))
}

/// 点开后在下方展开属性。
fn details_opener(name: String, content: impl IntoView) -> impl IntoView {
    widget(ListItem::new("").accessible_name(name).auto_height(true))
        .css(css! { padding: 0; border-radius: theme(radius-sm); })
        .on_cx(send::<_, Activate>(Msg::ToggleDetails))
        .children(content)
}

fn title_style() -> NodeStyle {
    let mut style = NodeStyle::default();
    style.set_type_role(Some(TypeRole::Display));
    style.set_type_weight(Some(TextWeight::Semibold));
    style.set_foreground(Some(SemanticColorRole::Text));
    let layout = style.layout_mut();
    layout.width = Some(LengthSpec::Fill);
    layout.line_height = Some(nana_ui::core::LineHeightSpec::Relative(TITLE_LINE));
    style
}

fn title_input(ui: Ui, value: impl StorePath<Value = String>) -> AnyView {
    let node = node_ref();
    on_mount(move |cx| {
        if let Some(id) = node.get_untracked() {
            mentions::register(ui, TITLE, id, cx);
        }
    });
    let editor = title_editor(
        node,
        value,
        move || untitled(&ui.shelf.get()),
        move |key| {
            let finish = key.logical.0.as_ref() == "Enter";
            if finish {
                ui.editor_key.set(Some(EditorKey::Finish));
            }
            finish
        },
    );
    writing(ui, TITLE, editor).into_any()
}

/// 大字号的名称。`keys` 先看到每次按下的键，返回真就不再输入。
pub fn title_editor(
    node: NodeRef,
    value: impl StorePath<Value = String>,
    hint: impl Fn() -> String + Send + 'static,
    keys: impl Fn(&KeyInput) -> bool + Send + 'static,
) -> impl IntoView {
    on_mount(move |cx| {
        if let Some(id) = node.get_untracked() {
            let entity = Entity::<RichTextEditor>::from_stable_id(id);
            let _ = cx.on_key(entity, move |key| key.is_pressed() && keys(key));
        }
    });
    // `TextArea` 只有控件字号，大字号的名称用富文本编辑器，只取文字。
    let editor = widget(
        RichTextEditor::new("")
            .accessible_name(TITLE)
            .style(title_style()),
    )
    .node_ref(node)
    .bind(move |view| {
        let title = value.get();
        if view.value.text() != title {
            mentions::replace_text(view, title.into());
        }
    })
    .on(move |event: &RichTextEditorEvent| {
        if let RichTextEditorEvent::Changed(text) = event {
            value.set(text.text().into());
        }
    });
    let placeholder = widget(Text::new("").style({
        let mut style = title_style();
        style.set_foreground(Some(SemanticColorRole::Faint));
        style
    }))
    .css(css! { position: absolute; left: 0; top: 0; pointer-events: none; })
    .value(hint)
    .visible(move || value.with(String::is_empty));
    column()
        .css(css! { width: 100%; position: relative; })
        .children((placeholder, editor))
}

/// 规则的名称就是主张本身，在属性里分三处填写。
fn rule_title(ui: Ui) -> impl IntoView {
    let title = computed(move || super::path_title(ui));
    dynamic(title, move |title| {
        details_opener(
            title.clone(),
            widget(Text::new(title.clone()).style(title_style())),
        )
    })
}

/// 与这条传闻说法不同的确定规则。
pub fn disputed<'a>(
    disputes: &'a HashMap<String, String>,
    entity: Option<&EntityRef>,
) -> Option<&'a str> {
    disputes.get(&entity?.entity_id).map(String::as_str)
}

/// 用一句话写出现状，没有可说的就不显示。
pub fn state(forms: &Forms, kind: Kind, disputed: Option<&str>) -> String {
    let joined = |parts: &[String]| {
        parts
            .iter()
            .map(|part| part.trim())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("，")
    };
    let sentence = match kind {
        Kind::Entry => match forms.entry.status.as_str() {
            "ready" => String::new(),
            "draft" => "还是草稿".into(),
            other => other.into(),
        },
        Kind::Character => {
            let faction = forms.character.faction.trim();
            let aliases = forms.character.aliases.trim();
            joined(&[prefixed("属于", faction), prefixed("又叫", aliases)])
        }
        Kind::Event => joined(&[
            forms.event.time_label.clone(),
            prefixed("发生在", forms.event.location.trim()),
        ]),
        Kind::Axiom => {
            let scope = joined(&[
                forms.axiom.scope_time.clone(),
                forms.axiom.scope_location.clone(),
            ]);
            let doubt = if is_rumor(forms.axiom.certainty) {
                match disputed {
                    Some(rule) => format!("只是传闻，与确定的“{rule}”说法不同"),
                    None => "只是传闻".into(),
                }
            } else {
                String::new()
            };
            joined(&[prefixed("只适用于", &scope), doubt])
        }
    };
    if sentence.is_empty() {
        sentence
    } else {
        format!("{sentence}。")
    }
}

fn prefixed(prefix: &str, value: &str) -> String {
    if value.is_empty() {
        String::new()
    } else {
        format!("{prefix}{value}")
    }
}

// ---- 正文 ----

fn passage(ui: Ui, kind: Kind, name: &'static str) -> AnyView {
    let forms = ui.forms;
    match (kind, name) {
        (Kind::Entry, "摘要") => mentions::passage(ui, name, forms.entry().summary()),
        (Kind::Entry, _) => mentions::passage(ui, name, forms.entry().body()),
        (Kind::Character, "简介") => mentions::passage(ui, name, forms.character().summary()),
        (Kind::Character, "动机") => mentions::passage(ui, name, forms.character().motivations()),
        (Kind::Character, "目标") => mentions::passage(ui, name, forms.character().goals()),
        (Kind::Character, "恐惧") => mentions::passage(ui, name, forms.character().fears()),
        (Kind::Character, _) => mentions::passage(ui, name, forms.character().appearance()),
        (Kind::Event, "经过") => mentions::passage(ui, name, forms.event().description()),
        (Kind::Event, _) => mentions::passage(ui, name, forms.event().outcome()),
        (Kind::Axiom, _) => mentions::passage(ui, name, forms.axiom().natural_language()),
    }
}

// ---- 属性 ----

fn own(ui: Ui, label: &'static str, control: impl IntoView) -> El<SettingsRow, impl IntoView> {
    property(label, writing(ui, label, control))
}

fn text(
    ui: Ui,
    label: &'static str,
    placeholder: &'static str,
    value: impl Writable<String>,
) -> impl IntoView {
    own(ui, label, line_input(label, placeholder, value))
}

fn details(ui: Ui, kind: Kind) -> AnyView {
    match kind {
        Kind::Entry => {
            let form = ui.forms.entry();
            group_block((
                text(ui, "类型", "地点、组织、物品…", form.entry_type()),
                own(ui, "状态", entry_status(ui)),
                text(ui, "标签", "用逗号分隔", form.tags()),
            ))
            .into_any()
        }
        Kind::Character => {
            let form = ui.forms.character();
            group_block((
                property_link(
                    ui,
                    "所属势力",
                    &LINK_FIELDS[0],
                    form.faction(),
                    form.links(),
                ),
                text(ui, "别名", "用逗号分隔", form.aliases()),
                text(ui, "标签", "用逗号分隔", form.tags()),
            ))
            .into_any()
        }
        Kind::Event => {
            let form = ui.forms.event();
            (
                group_block((
                    text(ui, "时间", "例如：北境历 312 年冬", form.time_label()),
                    property_link(
                        ui,
                        "发生在哪里",
                        &LINK_FIELDS[1],
                        form.location(),
                        form.links(),
                    ),
                    text(ui, "开始", "可选", form.start_label()),
                    text(ui, "结束", "可选", form.end_label()),
                    number(ui, "时间线顺序", "数字越小越早", form.sort_key()),
                    number(ui, "重要度", "1 到 5", form.importance()),
                    text(ui, "标签", "用逗号分隔", form.tags()),
                )),
                participants(ui),
            )
                .into_any()
        }
        Kind::Axiom => {
            let form = ui.forms.axiom();
            (
                group_block((
                    property_link(
                        ui,
                        "例如：法术",
                        &LINK_FIELDS[2],
                        form.subject(),
                        form.links(),
                    ),
                    text(ui, "谓语", "例如：消耗", form.predicate()),
                    property_link(
                        ui,
                        "例如：施法者的记忆",
                        &LINK_FIELDS[3],
                        form.object(),
                        form.links(),
                    ),
                )),
                group_block((
                    text(ui, "适用时间", "留空表示始终成立", form.scope_time()),
                    property_link(
                        ui,
                        "留空表示处处成立",
                        &LINK_FIELDS[4],
                        form.scope_location(),
                        form.links(),
                    ),
                    own(ui, "确定度", certainty(ui)),
                    text(ui, "标签", "用逗号分隔", form.tags()),
                )),
            )
                .into_any()
        }
    }
}

fn certainty(ui: Ui) -> impl IntoView {
    const RULE: &str = "rule";
    const TALE: &str = "rumor";
    let certainty = ui.forms.axiom().certainty();
    select()
        .label(Some(Arc::from("确定度")))
        .width(Some(LengthSpec::Fill))
        .options(|| {
            vec![
                SelectOption::new(RULE, "确定"),
                SelectOption::new(TALE, "传闻"),
            ]
        })
        .value(move || {
            Some(Arc::from(if is_rumor(certainty.get()) {
                TALE
            } else {
                RULE
            }))
        })
        .on(move |event: &SelectChanged| {
            let rumor = event.value.as_ref() == TALE;
            // 再选一次同样的说法时保留原来的数值。
            if rumor != is_rumor(certainty.get_untracked()) {
                certainty.set(if rumor { RUMOR } else { 1.0 });
            }
        })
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

/// 数值的取值范围写在名称旁的帮助里，行高不变。
fn number(
    ui: Ui,
    label: &'static str,
    range: &'static str,
    value: impl Writable<f64>,
) -> impl IntoView {
    own(
        ui,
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
        "参与者",
        (),
        writing(
            ui,
            "参与者",
            column()
                .css(css! { gap: theme(space-sm); width: 100%; })
                .children((
                    when(
                        move || entities.with(|items| !items.is_empty()),
                        move || group_block(rows()),
                    ),
                    add,
                )),
        ),
    )
}
