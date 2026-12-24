//! 章节：正文占主要位置，与设定矛盾的原句加下划线，右侧一次说明一处。

use std::{collections::BTreeSet, ops::Range, sync::Arc};

use ameya_core::{
    domain::chapter::{Finding, Resolution},
    services::{
        chapters::{ChapterReview, ChapterState},
        jobs::{AiJob, JobInput},
        timeline::Timeline,
    },
    studio::ImportSource,
};
use nana_ui::{
    code_editor::{RichTextEditor, RichTextEditorEvent},
    css, icons_tabler as tabler,
    runtime::{
        rich::RichText,
        view::{
            action_menu_item, button, column, computed, disclosure_toggle, dynamic, each, node_ref,
            row, theme_signal, watch_effect, when, widget, AnyView, Computed, IntoView, NodeRef,
        },
        ActionMenu, Activate, Dialog, DialogToggled, ListItem, SelectOption, Text,
    },
    theme::SpacingStep,
    widgets::{ReorderItem, ReorderList, ReorderListEvent},
    ButtonKind,
};

use super::{
    action,
    audit::{keep_form, tabs},
    body, buttons,
    experience::told,
    field, line, line_input, long_input, mentions, muted, primary, quiet, reading_column,
    reading_style, reading_title, row_action, strong, value_menu, Msg,
};
use crate::{
    rich_convert::mark_conflict,
    ui::{send, Ui},
};

/// 参考过的资料最多写出几个名称。
const NAMED: usize = 6;

pub fn page(ui: Ui) -> impl IntoView {
    dynamic(ui.chapter_open, move |open| match open {
        Some(id) => chapter(ui, id.clone()).into_any(),
        None => list(ui).into_any(),
    })
}

// ---- 清单 ----

fn list(ui: Ui) -> impl IntoView {
    let none = move || ui.chapters.with(Vec::is_empty);
    reading_column((
        reading_title(
            "检查",
            (tabs(ui), primary("添加章节", Msg::EditChapter(None))),
        ),
        when(none, || {
            column()
                .css(css! { padding: 0 theme(space-xxxl); })
                .children(body("粘贴写好的正文，找出它与设定矛盾的地方。"))
        }),
        widget(
            ReorderList::default()
                .live_rows(true)
                .label("章节")
                .spacing_step(SpacingStep::Xxs),
        )
        .bind(move |list| {
            list.items = ui.chapters.with(|chapters| {
                chapters
                    .iter()
                    .map(|item| {
                        ReorderItem::new(item.chapter.id.as_str(), item.chapter.title.as_str())
                    })
                    .collect()
            });
        })
        .on_cx(|_, event: &ReorderListEvent, cx| match event {
            ReorderListEvent::Select(id) => {
                cx.dispatch_program_all(Msg::OpenChapter(id.to_string()));
            }
            ReorderListEvent::Reorder { source, before } => {
                cx.dispatch_program_all(Msg::ArrangeChapter {
                    id: source.to_string(),
                    before: before.as_ref().map(ToString::to_string),
                });
            }
            _ => {}
        })
        .children(each(ui.chapters, Clone::clone, |review: ChapterReview| {
            let text = told(&review.chapter.title, &standing(&review));
            widget(
                ListItem::new("")
                    .accessible_name(review.chapter.title)
                    .auto_height(true),
            )
            .css(css! { padding: theme(space-md) theme(space-xxxl); border-radius: theme(radius-md); })
            .on_cx(send::<_, Activate>(Msg::OpenChapter(review.chapter.id)))
            .children(widget(Text::new("").content(text).style(reading_style())))
        })),
    ))
}

/// 清单里的一句话：这一章现在怎么样。
fn standing(review: &ChapterReview) -> String {
    match &review.state {
        ChapterState::Unchecked => "还没检查。".into(),
        ChapterState::TextChanged => "正文改过，可以重新检查。".into(),
        ChapterState::SettingChanged(_) => "设定已变，建议重新检查。".into(),
        ChapterState::Checked => match review.open().count() {
            0 if review.findings.is_empty() => "没有发现矛盾。".into(),
            0 => "矛盾都处理过了。".into(),
            count => format!("还有 {count} 处矛盾要处理。"),
        },
    }
}

// ---- 一章 ----

fn current(ui: Ui, id: String) -> Computed<Option<ChapterReview>> {
    computed(move || {
        ui.chapters.with(|chapters| {
            chapters
                .iter()
                .find(|review| review.chapter.id == id)
                .cloned()
        })
    })
}

fn running(ui: Ui, id: String) -> Computed<Option<AiJob>> {
    computed(move || {
        ui.jobs.with(|jobs| {
            jobs.iter()
                .find(|job| {
                    job.is_active()
                        && matches!(job.input(), Ok(JobInput::ChapterCheck { chapter, .. }) if chapter == id)
                })
                .cloned()
        })
    })
}

fn chapter(ui: Ui, id: String) -> impl IntoView {
    let review = current(ui, id.clone());
    let title =
        computed(move || review.with(|review| Some(review.as_ref()?.chapter.title.clone())));
    let notes =
        computed(move || review.with(|review| review.as_ref().map(notes).unwrap_or_default()));
    let page = node_ref();
    let paragraphs = computed(move || review.with(|review| review.as_ref().map(paragraphs)));
    column()
        .css(css! { width: 100%; height: 100%; })
        .children(
            reading_column((
                reading_title(
                    move || title.get().unwrap_or_default(),
                    tools(ui, id),
                ),
                dynamic(notes, |notes| {
                    notes
                        .iter()
                        .map(|note| {
                            column()
                                .css(css! { padding: 0 theme(space-xxxl) theme(space-md) theme(space-xxxl); })
                                .children(body(note.clone()))
                                .into_any()
                        })
                        .collect::<Vec<_>>()
                }),
                dynamic(paragraphs, move |paragraphs| {
                    let paragraphs = paragraphs.clone()?;
                    Some(
                        column()
                            .css(css! { width: 100%; padding: 0 theme(space-xxxl); gap: theme(space-md); })
                            .children(
                                paragraphs
                                    .into_iter()
                                    .map(|part| paragraph(ui, page, part))
                                    .collect::<Vec<_>>(),
                            ),
                    )
                }),
                gone(ui, review),
            ))
            .node_ref(page),
        )
}

fn tools(ui: Ui, id: String) -> impl IntoView {
    let place = {
        let id = id.clone();
        computed(move || {
            ui.chapters.with(|chapters| {
                chapters
                    .iter()
                    .find(|review| review.chapter.id == id)
                    .and_then(|review| review.chapter.event_id.clone())
                    .unwrap_or_default()
            })
        })
    };
    let job = running(ui, id.clone());
    let (placed, checked) = (id.clone(), id.clone());
    (
        value_menu(
            "这一章发生在",
            tabler::CLOCK,
            move || {
                ui.library.with(|library| {
                    std::iter::once(SelectOption::new("", "不限时间"))
                        .chain(Timeline::new(library).events().iter().map(|event| {
                            SelectOption::new(event.id.clone(), format!("「{}」之后", event.title))
                        }))
                        .collect()
                })
            },
            move || Some(Arc::from(place.get())),
            move |event| Msg::PlaceChapter {
                id: placed.clone(),
                event: Some(event.to_string()).filter(|event| !event.is_empty()),
            },
        ),
        dynamic(job, move |job| match job {
            Some(job) => row()
                .css(css! { gap: theme(space-sm); align-items: center; })
                .children((
                    muted("正在检查…"),
                    row_action("取消", Msg::CancelJob(job.id.clone())),
                ))
                .into_any(),
            None => primary("检查", Msg::AskCheck(checked.clone())).into_any(),
        }),
        widget(
            ActionMenu::new()
                .trigger_icon(tabler::DOTS, "更多操作")
                .trigger_kind(ButtonKind::Ghost),
        )
        .children((
            action_menu_item("改名或替换正文…")
                .on_cx(send::<_, Activate>(Msg::EditChapter(Some(id.clone())))),
            action_menu_item("删除这一章").on_cx(send::<_, Activate>(Msg::DeleteChapter(id))),
        )),
    )
}

/// 标题下方的说明，正常情况下没有。
fn notes(review: &ChapterReview) -> Vec<String> {
    let mut notes = Vec::new();
    match &review.state {
        ChapterState::Unchecked => {}
        ChapterState::TextChanged => {
            notes.push("正文或发生的时间在检查后改过，结果可能过时，可以重新检查。".into());
        }
        ChapterState::SettingChanged(names) => notes.push(format!(
            "设定已变：{}在检查后改过，建议重新检查。",
            named(names.iter().map(String::as_str))
        )),
        ChapterState::Checked if review.findings.is_empty() => {
            let sources = review.chapter.check.iter().flat_map(|check| &check.sources);
            let names: Vec<_> = sources.map(|source| source.title.as_str()).collect();
            notes.push(if names.is_empty() {
                "没有发现矛盾，不过这一章没有提到任何已有的资料。".into()
            } else {
                format!("没有发现矛盾，参考了{}。", named(names.into_iter()))
            });
        }
        ChapterState::Checked => {}
    }
    for missed in review.chapter.check.iter().flat_map(|check| &check.missed) {
        notes.push(format!("从“{missed}…”开始的一段没有检查成功。"));
    }
    notes
}

fn named<'a>(names: impl ExactSizeIterator<Item = &'a str>) -> String {
    let total = names.len();
    let list = names
        .take(NAMED)
        .map(|name| format!("「{name}」"))
        .collect::<String>();
    if total > NAMED {
        format!("{list}等 {total} 项")
    } else {
        list
    }
}

// ---- 正文 ----

#[derive(Clone, PartialEq)]
struct Paragraph {
    text: String,
    marks: Vec<Mark>,
}

#[derive(Clone, PartialEq)]
struct Mark {
    range: Range<usize>,
    finding: String,
    settled: bool,
}

/// 摘录可能跨段，每一段只标出落在自己里面的部分。
fn paragraphs(review: &ChapterReview) -> Vec<Paragraph> {
    let body = &review.chapter.body;
    let places: Vec<_> = review
        .findings
        .iter()
        .filter_map(|finding| {
            let start = body.find(&finding.quote)?;
            Some((start..start + finding.quote.len(), finding))
        })
        .collect();
    let mut start = 0;
    body.split('\n')
        .map(|text| {
            let own = start..start + text.len();
            start = own.end + 1;
            let marks = places
                .iter()
                .filter_map(|(place, finding)| {
                    let range = place.start.max(own.start)..place.end.min(own.end);
                    (range.start < range.end).then(|| Mark {
                        range: range.start - own.start..range.end - own.start,
                        finding: finding.id.clone(),
                        settled: finding.resolution != Resolution::Open,
                    })
                })
                .collect();
            Paragraph {
                text: text.into(),
                marks,
            }
        })
        .collect()
}

fn paragraph(ui: Ui, page: NodeRef, part: Paragraph) -> AnyView {
    if part.marks.is_empty() {
        return widget(Text::new(part.text).style(reading_style())).into_any();
    }
    let node = node_ref();
    let theme = theme_signal();
    let ids: BTreeSet<_> = part.marks.iter().map(|mark| mark.finding.clone()).collect();
    let shown = computed(move || {
        ui.finding
            .with(|finding| finding.clone().filter(|id| ids.contains(id)))
    });
    watch_effect(move || {
        if let (true, Some(page), Some(node)) =
            (shown.with(Option::is_some), page.get(), node.get())
        {
            ui.unseen.update(|unseen| unseen.push((page, node)));
        }
    });
    let marks = part.marks.clone();
    let text = part.text.clone();
    let mut editor = RichTextEditor::new("")
        .accessible_name("有矛盾的一段")
        .style(reading_style());
    editor.read_only = true;
    widget(editor)
        .node_ref(node)
        .bind(move |view| {
            let value = theme.with(|theme| {
                let palette = theme.palette();
                let mut rich = RichText::new(text.as_str());
                // 正在看的最后画，重叠时盖在上面。
                let current = shown.get();
                let mut marks: Vec<_> = marks.iter().collect();
                marks.sort_by_key(|mark| Some(&mark.finding) == current.as_ref());
                for mark in marks {
                    let line = if mark.settled {
                        mentions::colors(theme).underline
                    } else {
                        palette.danger.as_rgba_array()
                    };
                    let background = (Some(&mark.finding) == current.as_ref())
                        .then(|| palette.accent_soft_pressed.as_rgba_array());
                    mark_conflict(&mut rich, mark.range.clone(), line, background);
                }
                rich
            });
            if view.value != value {
                view.value = value;
            }
        })
        .on(move |event: &RichTextEditorEvent| {
            if let RichTextEditorEvent::SelectionChanged { selection, .. } = event {
                let at = selection.end;
                let hit = part
                    .marks
                    .iter()
                    .find(|mark| mark.range.start <= at && at <= mark.range.end);
                if let Some(mark) = hit {
                    ui.keeping.set(false);
                    ui.finding.set(Some(mark.finding.clone()));
                }
            }
        })
        .into_any()
}

/// 正文换过以后找不到原句的发现。
fn gone(ui: Ui, review: Computed<Option<ChapterReview>>) -> impl IntoView {
    let rows = computed(move || {
        review.with(|review| {
            review.as_ref().map_or_else(Vec::new, |review| {
                review
                    .findings
                    .iter()
                    .filter(|finding| !review.holds(finding))
                    .cloned()
                    .collect()
            })
        })
    });
    when(
        move || !rows.with(Vec::is_empty),
        move || {
            column()
                .css(css! { width: 100%; padding: theme(space-page) 0 0 0; gap: theme(space-sm); })
                .children((
                    column()
                        .css(css! { padding: 0 theme(space-xxxl); })
                        .children(
                            disclosure_toggle("已不在正文中", ui.gone_open)
                                .on_toggle(move |open| ui.gone_open.set(open)),
                        ),
                    when(
                        move || ui.gone_open.get(),
                        move || {
                            each(rows, Clone::clone, |finding: Finding| {
                                let text = RichText::new(format!("“{}”", finding.quote));
                                line(finding.note, text, (), Msg::ShowFinding(finding.id))
                            })
                        },
                    ),
                ))
        },
    )
}

// ---- 右侧：一处矛盾 ----

pub fn finding(ui: Ui, id: String) -> impl IntoView {
    let shown = computed({
        let id = id.clone();
        move || {
            ui.chapters.with(|chapters| {
                chapters
                    .iter()
                    .flat_map(|review| &review.findings)
                    .find(|finding| finding.id == id)
                    .cloned()
            })
        }
    });
    let next = computed(move || ui.next_finding().filter(|next| *next != id));
    column()
        .css(css! { width: 100%; gap: theme(space-xxxl); padding: 0 theme(space-xl); })
        .children((
            dynamic(shown, move |finding| Some(explained(ui, finding.clone()?))),
            dynamic(next, |next| {
                let next = next.clone()?;
                Some(
                    row()
                        .css(css! { width: 100%; justify-content: flex-end; })
                        .children(quiet("下一处", Msg::ShowFinding(next))),
                )
            }),
        ))
}

fn explained(ui: Ui, finding: Finding) -> impl IntoView {
    let title = finding.entity_title.clone();
    column()
        .css(css! { width: 100%; gap: theme(space-xl); })
        .children((
            strong(finding.note.clone()),
            line(
                format!("打开{title}"),
                super::linked(&format!("「{title}」里写着：{}", finding.basis), &title),
                (),
                Msg::Open(finding.entity.clone()),
            )
            .css(css! { padding: 0; }),
            handling(ui, finding),
        ))
}

fn handling(ui: Ui, finding: Finding) -> impl IntoView {
    let settle = |resolution, reason: String| Msg::SettleFinding {
        id: finding.id.clone(),
        resolution,
        reason,
    };
    let settled = match finding.resolution {
        Resolution::Open => None,
        Resolution::Text => Some("你决定改正文。".to_string()),
        Resolution::Setting => Some("你决定改设定。".into()),
        Resolution::Kept => Some(format!("都保留：{}", finding.reason)),
    };
    if let Some(settled) = settled {
        return column()
            .css(css! { width: 100%; gap: theme(space-md); align-items: flex-start; })
            .children((
                body(settled),
                action("重新处理", settle(Resolution::Open, String::new())),
            ))
            .into_any();
    }
    let text = settle(Resolution::Text, String::new());
    let setting = settle(Resolution::Setting, String::new());
    let id = finding.id.clone();
    dynamic(ui.keeping, move |keeping| {
        if *keeping {
            let id = id.clone();
            return keep_form(ui, move |reason| Msg::SettleFinding {
                id: id.clone(),
                resolution: Resolution::Kept,
                reason,
            })
            .into_any();
        }
        row()
            .css(css! { width: 100%; gap: theme(space-sm); flex-wrap: wrap; align-items: center; })
            .children((
                action("改正文", text.clone()),
                action("改设定", setting.clone()),
                button("都保留")
                    .kind(ButtonKind::Subtle)
                    .on(move |_: &Activate| {
                        ui.keep_reason.set(String::new());
                        ui.keeping.set(true);
                    }),
            ))
            .into_any()
    })
    .into_any()
}

// ---- 添加和替换 ----

pub fn dialog(ui: Ui) -> impl IntoView {
    let editing = move || ui.chapter_edited.with(Option::is_some);
    let blank = move || ui.chapter_text.with(|text| text.trim().is_empty());
    widget(Dialog::new(""))
        .bind(move |dialog| {
            dialog.title = Arc::from(if editing() {
                "修改章节"
            } else {
                "添加章节"
            });
        })
        .open(ui.chapter_dialog)
        .on_cx(|_, event: &DialogToggled, cx| {
            if !event.open {
                cx.dispatch_program_all(Msg::CloseChapterDialog);
            }
        })
        .body(
            column()
                .css(css! { gap: theme(space-xl); width: 100%; })
                .children((
                    when(editing, move || {
                        field("名称", line_input("名称", "例如：第一章", ui.chapter_name))
                    }),
                    long_input(
                        "正文",
                        "粘贴写好的正文，或者选择 Markdown、文本、Word 文件",
                        8,
                        ui.chapter_text,
                    ),
                    muted(move || {
                        if editing() {
                            "正文留空就保持不变。替换后，还在原文里的处理结果会保留。"
                        } else {
                            "有几个章节标题就拆成几章。正文只用来检查，不会改动。"
                        }
                        .to_string()
                    }),
                )),
        )
        .footer(
            buttons().children((
                action("选择文件…", Msg::PickChapters),
                button("")
                    .label(move || if editing() { "保存" } else { "添加" }.to_string())
                    .kind(ButtonKind::Primary)
                    .disabled(move || !editing() && blank())
                    .on_cx(move |_, _: &Activate, cx| {
                        let text = ui.chapter_text.get_untracked();
                        let source = (!text.trim().is_empty()).then_some(ImportSource::Text(text));
                        cx.dispatch_program_all(Msg::SaveChapter(source));
                    }),
            )),
        )
}
