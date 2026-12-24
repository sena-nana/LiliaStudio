//! 资料：没有选中对象时是一类资料的清单，选中后是这个对象的档案。

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use ameya_core::services::batch::BatchChange;
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            button, column, computed, dynamic, each_virtual, empty_state, node_ref, on_mount, row,
            signal, text_input, when, widget, Computed, El, IntoView,
        },
        Activate, Button, IconButton, LengthSpec, ListItem, SelectOption, SemanticColorRole,
        TextSubmitted,
    },
    theme::{SpacingStep, TypeRole},
    ButtonKind,
};

use super::{
    action, body, dock, line_input, muted, object, picker, primary, raised, reading_column,
    reading_title, row_action, strong, typed, Msg,
};
use crate::ui::{listed, objects, Batch, Kind, ObjectRow, Shelf, Ui, SORT_RECENT, SORT_TITLE};

/// 批量修改时最多列出几个已有的标签或类型。
const BATCH_CHOICES: usize = 8;
/// 清单行的估算高度，实际高度由布局测量。
const ROW_HEIGHT: f32 = 68.0;

pub fn page(ui: Ui) -> impl IntoView {
    dynamic(ui.editor, move |editor| match editor {
        None => dynamic(ui.shelf, move |shelf| collection(ui, shelf.clone())).into_any(),
        Some(editor) => object::page(ui, editor.kind).into_any(),
    })
    .grow()
}

fn collection(ui: Ui, shelf: Shelf) -> impl IntoView {
    let refining = signal(false);
    let all = computed({
        let shelf = shelf.clone();
        move || {
            ui.library.with(|library| {
                objects(library)
                    .into_iter()
                    .filter(|row| row.shelf == shelf)
                    .collect::<Vec<ObjectRow>>()
            })
        }
    });
    let rows = computed(move || all.with(|rows| listed(ui, rows)));
    let blank = move || all.with(Vec::is_empty);
    let empty = shelf.clone();
    let kind = shelf.kind;
    column().css(css! { width: 100%; height: 100%; }).children((
        when(blank, move || {
            let fresh = ui
                .library
                .with_untracked(|library| objects(library).is_empty());
            super::centered(
                empty_state(format!("还没有{}", empty.label()))
                    .message(Some(Arc::from(purpose(empty.kind))))
                    .icon(empty.icon())
                    .action(row().css(css! { gap: theme(space-sm); }).children((
                        fresh.then(|| primary("导入已有设定", Msg::OpenImport)),
                        action(format!("新建{}", empty.label()), Msg::New(empty.clone())).kind(
                            if fresh {
                                ButtonKind::Subtle
                            } else {
                                ButtonKind::Primary
                            },
                        ),
                    ))),
            )
        }),
        when(
            move || !blank(),
            move || {
                let refined = move || refining.get() || ui.refined();
                let conditions = shelf.clone();
                reading_column((
                    reading_title(
                        shelf.label().to_string(),
                        (
                            widget(
                                IconButton::new(tabler::ADJUSTMENTS_HORIZONTAL, "筛选和排序")
                                    .with_tooltip("筛选和排序"),
                            )
                            .on(move |_: &Activate| {
                                let shown = refining.get_untracked() || ui.refined();
                                refining.set(!shown);
                                ui.clear_refinement();
                            }),
                            primary("新建", Msg::New(shelf.clone())),
                        ),
                    ),
                    when(refined, move || refinement(ui, &conditions, all)),
                    when(
                        move || rows.with(Vec::is_empty),
                        || {
                            column()
                                .css(css! { padding: 0 theme(space-xxxl); })
                                .children(muted("没有匹配的对象，换个条件试试。"))
                        },
                    ),
                    each_virtual(rows, ObjectRow::clone, ROW_HEIGHT, move |row| {
                        entry(ui, row)
                    })
                    .within_nearest_scroll()
                    .measured()
                    .gap_step(SpacingStep::Xxs),
                ))
            },
        )
        .grow(),
        when(
            move || !ui.picked.with(Vec::is_empty),
            move || {
                // 和清单同宽。
                dock(raised(batch_bar(ui, kind, all)).css(css! { max-width: 680px; }))
            },
        ),
    ))
}

/// 关键词、这类资料的一个字段、标签和排序。
fn refinement(ui: Ui, shelf: &Shelf, all: Computed<Vec<ObjectRow>>) -> impl IntoView {
    let options = move |everything: &'static str, values: fn(&ObjectRow) -> Vec<&str>| {
        computed(move || {
            all.with(|rows| {
                let values: BTreeSet<_> = rows
                    .iter()
                    .flat_map(values)
                    .filter(|value| !value.is_empty())
                    .collect();
                std::iter::once(SelectOption::new("", everything))
                    .chain(
                        values
                            .into_iter()
                            .map(|value| SelectOption::new(value, value)),
                    )
                    .collect::<Vec<_>>()
            })
        })
    };
    let (every, natural) = match shelf.kind {
        Kind::Entry => ("全部状态", "最近修改"),
        Kind::Character => ("全部阵营", "最近修改"),
        Kind::Event => ("全部地点", "时间先后"),
        Kind::Axiom => ("全部地点", "最近修改"),
    };
    let facets = options(every, |row| vec![&row.facet]);
    let conditions = options("全部状况", |row| vec![&row.condition]);
    let tags = options("全部标签", |row| {
        row.tags.iter().map(String::as_str).collect()
    });
    let events = shelf.kind == Kind::Event;
    let name = shelf.facet();
    let several = |options: Computed<Vec<SelectOption>>| move || options.with(Vec::len) > 1;
    row()
        .css(css! { width: 100%; padding: 0 theme(space-xxxl) theme(space-xl) theme(space-xxxl); gap: theme(space-sm); align-items: center; })
        .children((
            column()
                .css(css! { flex-grow: 1; min-width: 0; })
                .children(line_input("关键词", "名称或内容", ui.filter)),
            when(several(facets), move || {
                picker(name, tabler::FILTER, move || facets.get(), ui.facet)
            }),
            when(several(conditions), move || {
                picker("状况", tabler::HEARTBEAT, move || conditions.get(), ui.condition)
            }),
            when(several(tags), move || {
                picker("标签", tabler::TAG, move || tags.get(), ui.tag)
            }),
            picker(
                "排序",
                tabler::ARROWS_SORT,
                move || {
                    let mut options = vec![SelectOption::new("", natural)];
                    if events {
                        options.push(SelectOption::new(SORT_RECENT, "最近修改"));
                    }
                    options.push(SelectOption::new(SORT_TITLE, "名称"));
                    options
                },
                ui.sort,
            ),
        ))
}

/// 选中多项之后的操作，标签和类型可以选已有的，也可以写新的。
fn batch_bar(ui: Ui, kind: Kind, all: Computed<Vec<ObjectRow>>) -> impl IntoView {
    let start = move |batch| {
        ui.batch_text.set(String::new());
        ui.batch.set(Some(batch));
    };
    column()
        .css(css! { width: 100%; gap: theme(space-md); padding: theme(space-xs) theme(space-md); })
        .children((
            row()
                .css(css! { width: 100%; gap: theme(space-sm); align-items: center; })
                .children((
                    column().css(css! { flex-grow: 1; }).children(body(move || {
                        format!("已选 {} 项", ui.picked.with(Vec::len))
                    })),
                    batch_button("加标签").on(move |_: &Activate| start(Batch::Tag)),
                    (kind == Kind::Entry).then(|| {
                        batch_button("改类型").on(move |_: &Activate| start(Batch::EntryType))
                    }),
                    action("删除", Msg::Batch(BatchChange::Delete)),
                    batch_button("取消选择").on(move |_: &Activate| ui.clear_picked()),
                )),
            dynamic(ui.batch, move |batch| {
                batch.map(|batch| batch_form(ui, batch, all))
            }),
        ))
}

fn batch_button(label: &'static str) -> El<Button> {
    button(label).kind(ButtonKind::Subtle)
}

fn batch_form(ui: Ui, batch: Batch, all: Computed<Vec<ObjectRow>>) -> impl IntoView {
    let label = match batch {
        Batch::Tag => "标签",
        Batch::EntryType => "类型",
    };
    let known = match batch {
        Batch::Tag => {
            let mut counts = BTreeMap::new();
            all.with(|rows| {
                for tag in rows.iter().flat_map(|row| &row.tags) {
                    *counts.entry(tag.clone()).or_insert(0) += 1;
                }
            });
            let mut tags: Vec<_> = counts.into_iter().collect();
            tags.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            tags.into_iter().map(|(tag, _)| tag).collect()
        }
        Batch::EntryType => {
            let current = ui.shelf.get_untracked();
            ui.library.with_untracked(|library| {
                Shelf::all(library)
                    .into_iter()
                    .filter(|shelf| shelf.kind == Kind::Entry && *shelf != current)
                    .map(|shelf| shelf.entry_type)
                    .collect::<Vec<_>>()
            })
        }
    };
    let hint = if known.is_empty() {
        format!("写下{label}")
    } else {
        format!("写下{label}，或选一个已有的")
    };
    let change = move |text: String| {
        Msg::Batch(match batch {
            Batch::Tag => BatchChange::AddTag(text),
            Batch::EntryType => BatchChange::SetEntryType(text),
        })
    };
    let input = node_ref();
    on_mount(move |cx| {
        let Some(id) = input.get_untracked() else {
            return;
        };
        if let Some(document) = cx.world().document_of(id) {
            let _ = cx.focus_node(document, id);
        }
    });
    column()
        .css(css! { width: 100%; gap: theme(space-md); })
        .children((
            text_input()
                .label(Some(Arc::from(label)))
                .placeholder(Arc::from(hint))
                .model(ui.batch_text)
                .width(Some(LengthSpec::Fill))
                .node_ref(input)
                .on_cx(move |_, _: &TextSubmitted, cx| {
                    cx.dispatch_program_all(change(ui.batch_text.get_untracked()));
                }),
            (!known.is_empty()).then(|| {
                row()
                    .css(css! { width: 100%; gap: theme(space-xs); flex-wrap: wrap; })
                    .children(
                        known
                            .into_iter()
                            .take(BATCH_CHOICES)
                            .map(|text| row_action(text.clone(), change(text)).into_any())
                            .collect::<Vec<_>>(),
                    )
            }),
        ))
}

fn entry(ui: Ui, object: ObjectRow) -> impl IntoView {
    let summary = (!object.summary.is_empty()).then(|| {
        typed(
            object.summary,
            TypeRole::CardTitle,
            SemanticColorRole::Muted,
        )
    });
    let (entity, picked) = (object.entity.clone(), object.entity);
    widget(
        ListItem::new("")
            .accessible_name(object.title.clone())
            .auto_height(true),
    )
    .css(css! { padding: theme(space-xl) theme(space-xxxl); border-radius: theme(radius-md); })
    .selected(move || ui.picked.with(|items| items.contains(&picked)))
    .on_cx(move |_, _: &Activate, cx| {
        let modifiers = cx.modifiers();
        if modifiers.control || modifiers.meta {
            ui.picked.update(
                |items| match items.iter().position(|item| *item == entity) {
                    Some(index) => drop(items.remove(index)),
                    None => items.push(entity.clone()),
                },
            );
        } else {
            cx.dispatch_program_all(Msg::Open(entity.clone()));
        }
    })
    .children(
        column()
            .css(css! { width: 100%; gap: theme(space-xs); align-items: flex-start; })
            .children((strong(object.title), summary)),
    )
}

fn purpose(kind: Kind) -> &'static str {
    match kind {
        Kind::Entry => "地点、组织、物品和设定是其他资料引用的基础。",
        Kind::Character => "写下角色是谁、想要什么，经历会随事件累计。",
        Kind::Event => "事件排进时间线，并把参与的角色连在一起。",
        Kind::Axiom => "规则写明世界里什么成立，检查据此找出冲突。",
    }
}
