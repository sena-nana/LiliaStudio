//! 待确认：导入发现的内容按来源分组，勾选即加入；点开一条才看到类型、合并对象和原文。

use std::{collections::HashSet, sync::Arc};

use ameya_core::{
    domain::proposal::Proposal,
    services::{
        jobs::{AiJob, JobInput},
        proposals::{gist, proposal_notes, ProposalNote},
    },
};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            checkbox, column, computed, dynamic, each_virtual, group_block, row, select, signal,
            text_input, widget, IntoView,
        },
        Activate, FocusWithinChanged, IconButton, Icons, LengthSpec, ListItem, SearchDropdownEvent,
        SelectChanged, SelectOption, SemanticColorRole, Text, TextSubmitted, ToggleChanged,
    },
    theme::{SpacingStep, TypeRole},
};

use super::{
    audit::tabs, body, dock, fact, muted, object_picker, primary, property, raised, reading_column,
    reading_style, reading_title, row_action, strong, tool, typed, Msg,
};
use crate::{
    rich_convert::tiptap_to_rich,
    ui::{entity_key, first_sentence, parse_entity, Kind, Shelf, Ui},
};

const ROW_HEIGHT: f32 = 64.0;

#[derive(Clone, PartialEq, Eq, Hash)]
enum Row {
    Source {
        name: String,
        proposals: Vec<String>,
    },
    Item(Box<Proposal>, Option<ProposalNote>),
}

pub fn page(ui: Ui) -> impl IntoView {
    let rows = computed(move || {
        ui.proposals.with(|proposals| {
            let mut notes = ui
                .library
                .with(|library| proposal_notes(library, proposals));
            let mut rows = Vec::new();
            for group in proposals.chunk_by(|a, b| a.batch_id == b.batch_id) {
                rows.push(Row::Source {
                    name: group[0].source.clone(),
                    proposals: group.iter().map(|item| item.id.clone()).collect(),
                });
                rows.extend(
                    group
                        .iter()
                        .map(|item| Row::Item(Box::new(item.clone()), notes.remove(&item.id))),
                );
            }
            rows
        })
    });
    column()
        .css(css! { width: 100%; height: 100%; })
        .children((
            reading_column((
                reading_title("检查", tabs(ui)),
                each_virtual(rows, identity, ROW_HEIGHT, move |row| match row {
                    Row::Source { name, proposals } => source(ui, name, proposals).into_any(),
                    Row::Item(proposal, note) => item(ui, *proposal, note).into_any(),
                })
                .within_nearest_scroll()
                .measured()
                .gap_step(SpacingStep::Xxs),
            ))
            .css(css! { flex-grow: 1; min-height: 0; }),
            dock(
                raised(
                    row()
                        .css(css! { width: 100%; gap: theme(space-sm); align-items: center; padding: theme(space-xs) theme(space-md); })
                        .children((
                            column().css(css! { flex-grow: 1; }).children(body(move || {
                                format!("待确认 {} 条", ui.proposals.with(Vec::len))
                            })),
                            primary(
                                move || format!("加入 {} 项", chosen(ui)),
                                Msg::AcceptProposals,
                            )
                            .disabled(move || chosen(ui) == 0),
                        )),
                )
                .css(css! { max-width: 680px; }),
            ),
        ))
}

fn chosen(ui: Ui) -> usize {
    ui.proposals.with(|proposals| {
        proposals
            .iter()
            .filter(|proposal| proposal.content.selected)
            .count()
    })
}

/// 勾选直接读信号；其他内容变了就换一行。
fn identity(row: &Row) -> Row {
    let mut row = row.clone();
    if let Row::Item(proposal, _) = &mut row {
        proposal.content.selected = false;
    }
    row
}

// ---- 来源 ----

fn source(ui: Ui, name: String, proposals: Vec<String>) -> impl IntoView {
    let ids: Arc<HashSet<String>> = Arc::new(proposals.iter().cloned().collect());
    let selected = computed({
        let ids = ids.clone();
        move || {
            ui.proposals.with(|pending| {
                pending
                    .iter()
                    .filter(|proposal| ids.contains(&proposal.id) && proposal.content.selected)
                    .count()
            })
        }
    });
    let total = proposals.len();
    let running = computed(move || {
        ui.jobs
            .with(|jobs| jobs.iter().find(|job| extracts(job, &ids)).cloned())
    });
    let (all, removed) = (proposals.clone(), proposals.clone());
    let label = name.clone();
    row()
        .css(css! { width: 100%; gap: theme(space-xl); align-items: center; padding: theme(space-xl) theme(space-xxxl); })
        .children((
            checkbox(name)
                .bind(move |mark| {
                    let selected = selected.get();
                    mark.checked = selected == total;
                    mark.indeterminate = selected > 0 && selected < total;
                })
                .on_cx(move |_, event: &ToggleChanged, cx| {
                    cx.dispatch_program_all(Msg::SelectProposals {
                        ids: all.clone(),
                        selected: event.checked,
                    });
                }),
            column().css(css! { flex-grow: 1; }),
            dynamic(running, move |job| match job {
                Some(job) => row()
                    .css(css! { gap: theme(space-sm); align-items: center; })
                    .children((
                        muted("正在识别…"),
                        row_action("取消", Msg::CancelJob(job.id.clone())),
                    ))
                    .into_any(),
                None => row_action(
                    "用 AI 识别",
                    Msg::AskExtract {
                        source: label.clone(),
                        proposals: proposals.clone(),
                    },
                )
                .into_any(),
            }),
            tool(tabler::X, "移除这一组", Msg::DismissProposals(removed)),
        ))
}

fn extracts(job: &AiJob, ids: &HashSet<String>) -> bool {
    job.is_active()
        && matches!(
            job.input(),
            Ok(JobInput::ImportExtract { proposals, .. })
                if proposals.iter().any(|id| ids.contains(id))
        )
}

// ---- 一条内容 ----

fn item(ui: Ui, proposal: Proposal, note: Option<ProposalNote>) -> impl IntoView {
    let id = proposal.id.clone();
    let selected = computed({
        let id = id.clone();
        move || {
            ui.proposals.with(|proposals| {
                proposals
                    .iter()
                    .any(|proposal| proposal.id == id && proposal.content.selected)
            })
        }
    });
    let open = computed({
        let id = id.clone();
        move || ui.proposal_open.with(|open| open.as_ref() == Some(&id))
    });
    let name = proposal.content.name.clone();
    let summary = first_sentence(&gist(&proposal.content));
    let summary = (!summary.is_empty())
        .then(|| typed(summary, TypeRole::CardTitle, SemanticColorRole::Muted));
    let explained = note.map(|note| {
        let (text, color) = match note {
            ProposalNote::Merge(title) => {
                (format!("补充到已有的「{title}」"), SemanticColorRole::Text)
            }
            ProposalNote::Known(title) => (
                format!("「{title}」里已经有这些内容"),
                SemanticColorRole::Text,
            ),
            ProposalNote::Similar(title) => (
                format!("可能和已有的「{title}」重复"),
                SemanticColorRole::Warning,
            ),
            ProposalNote::Repeated => (
                "和另一条待确认的内容同名".into(),
                SemanticColorRole::Warning,
            ),
        };
        typed(text, TypeRole::Body, color)
    });
    let (toggled, marked) = (id.clone(), id);
    column().css(css! { width: 100%; }).children((
        row()
            .css(css! { width: 100%; gap: theme(space-xs); align-items: flex-start; padding: 0 0 0 theme(space-xxxl); })
            .children((
                column()
                    .css(css! { width: fit-content; padding: theme(space-xl) 0; flex-shrink: 0; })
                    .children(
                        checkbox("")
                            .accessible_name(Some(Arc::<str>::from(format!("加入「{name}」"))))
                            .checked(move || selected.get())
                            .on_cx(move |_, event: &ToggleChanged, cx| {
                                cx.dispatch_program_all(Msg::SelectProposals {
                                    ids: vec![marked.clone()],
                                    selected: event.checked,
                                });
                            }),
                    ),
                widget(
                    ListItem::new("")
                        .accessible_name(name.clone())
                        .auto_height(true),
                )
                .css(css! { flex-grow: 1; flex-shrink: 1; flex-basis: 0; min-width: 0; padding: theme(space-xl); border-radius: theme(radius-md); })
                .on(move |_: &Activate| {
                    ui.proposal_open
                        .update(|open| *open = (open.as_ref() != Some(&toggled)).then(|| toggled.clone()));
                })
                .children(
                    column()
                        .css(css! { width: 100%; gap: theme(space-xs); align-items: flex-start; })
                        .children((strong(name), summary, explained)),
                ),
            )),
        dynamic(open, move |open| open.then(|| details(ui, &proposal))),
    ))
}

fn details(ui: Ui, proposal: &Proposal) -> impl IntoView {
    let content = &proposal.content;
    let found = [
        ("别名", content.aliases.join("、")),
        ("阵营", content.faction.clone()),
        ("时间", content.time_label.clone()),
        ("地点", content.location.clone()),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(label, value)| fact(label, value).into_any())
    .collect::<Vec<_>>();
    column()
        .css(css! { width: 100%; gap: theme(space-xl); padding: theme(space-md) theme(space-xxxl) theme(space-xxxl) theme(space-xxxl); })
        .children((
            group_block((
                property("名称", name(proposal)),
                property("类型", kind(ui, proposal)),
                property("加入到", target(ui, proposal)),
                found,
            )),
            (!content.path.is_empty()).then(|| muted(content.path.join(" / "))),
            widget(
                Text::new("")
                    .content(tiptap_to_rich(&content.body))
                    .style(reading_style()),
            )
            .css(css! { white-space: pre-wrap; }),
        ))
}

/// 写完离开才保存。
fn name(proposal: &Proposal) -> impl IntoView {
    let (id, before) = (proposal.id.clone(), proposal.content.name.clone());
    let value = signal(before.clone());
    let commit = move || {
        let name = value.get_untracked();
        (name.trim() != before).then(|| Msg::RenameProposal {
            id: id.clone(),
            name,
        })
    };
    let submit = commit.clone();
    column()
        .css(css! { width: 100%; })
        .on_cx(move |_, event: &FocusWithinChanged, cx| {
            if let Some(message) = (!event.focused).then(&commit).flatten() {
                cx.dispatch_program_all(message);
            }
        })
        .children(
            text_input()
                .label(Some(Arc::from("名称")))
                .model(value)
                .width(Some(LengthSpec::Fill))
                .on_cx(move |_, _: &TextSubmitted, cx| {
                    if let Some(message) = submit() {
                        cx.dispatch_program_all(message);
                    }
                }),
        )
}

/// 规则由主语、谓语和宾语组成，不能直接由一段文字得到。
fn kind(ui: Ui, proposal: &Proposal) -> impl IntoView {
    let id = proposal.id.clone();
    let mut shelves = ui.library.with_untracked(Shelf::all);
    shelves.retain(|shelf| shelf.kind != Kind::Axiom);
    let current = shelves.iter().find(|shelf| {
        shelf.kind.slug() == proposal.content.entity_type
            && shelf.entry_type == proposal.content.entry_type
    });
    let value = current.map(|shelf| Arc::<str>::from(shelf.label()));
    let options: Vec<_> = shelves
        .iter()
        .map(|shelf| SelectOption::new(shelf.label(), shelf.label()))
        .collect();
    select()
        .label(Some(Arc::from("类型")))
        .options(options)
        .value(value)
        .width(Some(LengthSpec::Fill))
        .on_cx(move |_, event: &SelectChanged, cx| {
            let chosen = shelves.iter().find(|shelf| *shelf.label() == *event.value);
            if let Some(shelf) = chosen {
                cx.dispatch_program_all(Msg::ClassifyProposal(id.clone(), shelf.clone()));
            }
        })
}

fn target(ui: Ui, proposal: &Proposal) -> impl IntoView {
    let id = proposal.id.clone();
    let slug = proposal.content.entity_type.clone();
    let key = proposal.content.merge.as_ref().map(entity_key);
    let selected = key.clone().map(Arc::<str>::from);
    let alone = key.is_some().then(|| {
        widget(IconButton::tool(Icons::Close, "改为新建").with_tooltip("改为新建")).on_cx({
            let id = id.clone();
            move |_, _: &Activate, cx| {
                cx.dispatch_program_all(Msg::MergeProposal(id.clone(), None));
            }
        })
    });
    row()
        .css(css! { width: 100%; gap: theme(space-xs); align-items: center; })
        .children((
            column().css(css! { flex-grow: 1; min-width: 0; }).children(
                object_picker(
                    ui,
                    "新建一项",
                    move |kind, _| kind.slug() == slug,
                    move || selected.clone(),
                )
                .on_cx(move |_, event: &SearchDropdownEvent, cx| {
                    if let SearchDropdownEvent::Select(key) = event {
                        cx.dispatch_program_all(Msg::MergeProposal(id.clone(), parse_entity(key)));
                    }
                }),
            ),
            alone,
        ))
}
