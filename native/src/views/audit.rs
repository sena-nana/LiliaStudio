//! 检查：一次展开一个问题，在这一页就能处理。建议和有意保留的收在底部。

use std::sync::Arc;

use ameya_core::services::{
    audit::{AuditIssue, AuditSeverity, AuditTarget, Remedy},
    batch::BatchChange,
};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            action_menu_item, button, column, computed, disclosure_toggle, dynamic, each,
            empty_state, node_ref, on_mount, row, settings_row, text_input, when, widget, AnyView,
            IntoView, SettingsRowElExt, Signal,
        },
        ActionMenu, Activate, LengthSpec, ListItem, SemanticColorRole, Text, TextSubmitted,
    },
    theme::TypeRole,
    ButtonKind,
};

use super::{
    action, body, centered, chapters, group_block, proposals, quiet, reading_column, reading_style,
    reading_title, row_action, strong, switcher, tab, typed, Msg,
};
use crate::ui::{send, AuditTab, Ui};

/// 按钮上的说法最多写几个字，全文在标题里。
const CLAIM_CHARS: usize = 12;

pub fn page(ui: Ui) -> impl IntoView {
    let current = computed(move || match ui.audit_tab.get() {
        AuditTab::Proposals if ui.proposals.with(Vec::is_empty) => AuditTab::Problems,
        tab => tab,
    });
    dynamic(current, move |tab| match tab {
        AuditTab::Problems => problems(ui).into_any(),
        AuditTab::Chapters => chapters::page(ui).into_any(),
        AuditTab::Proposals => proposals::page(ui).into_any(),
    })
}

/// 只有一类内容时不显示。
pub fn tabs(ui: Ui) -> impl IntoView {
    let shown = computed(move || {
        let chapters = ui.chapters.with(|chapters| !chapters.is_empty())
            || ui.audit_tab.get() == AuditTab::Chapters;
        let proposals = ui.proposals.with(|proposals| !proposals.is_empty());
        (chapters, proposals)
    });
    dynamic(shown, move |(chapters, proposals)| {
        let tabs: Vec<_> = [
            Some(tab(AuditTab::Problems, tabler::SHIELD_CHECK, "问题")),
            chapters.then(|| tab(AuditTab::Chapters, tabler::BOOK_2, "章节")),
            proposals.then(|| tab(AuditTab::Proposals, tabler::CHECKLIST, "待确认")),
        ]
        .into_iter()
        .flatten()
        .collect();
        (tabs.len() > 1).then(|| {
            switcher("检查", tabs, ui.audit_tab, move |tab| {
                ui.audit_tab.set(tab)
            })
        })
    })
}

fn problems(ui: Ui) -> impl IntoView {
    let empty = move || {
        ui.issues.with(Vec::is_empty)
            && ui.proposals.with(Vec::is_empty)
            && ui.chapters.with(Vec::is_empty)
    };
    column().css(css! { width: 100%; height: 100%; }).children((
        when(empty, || {
            centered(
                empty_state("没有发现问题")
                    .message(Some(Arc::from(
                        "规则冲突、断开的引用和未补全的设定会出现在这里，保存后立即重新检查。",
                    )))
                    .icon(tabler::SHIELD_CHECK)
                    .action(action("检查写好的正文", Msg::EditChapter(None))),
            )
        }),
        when(move || !empty(), move || content(ui)).grow(),
    ))
}

fn content(ui: Ui) -> impl IntoView {
    let pick = move |wanted: fn(&AuditIssue) -> bool| {
        computed(move || {
            ui.issues.with(|issues| {
                issues
                    .iter()
                    .filter(|issue| wanted(issue))
                    .cloned()
                    .collect::<Vec<_>>()
            })
        })
    };
    let problems = pick(AuditIssue::actionable);
    let hints = pick(|issue| issue.severity == AuditSeverity::Hint);
    let kept = pick(|issue| issue.kept.is_some());
    let links = computed(move || {
        hints.with(|issues| {
            issues
                .iter()
                .filter_map(|issue| match &issue.remedy {
                    Remedy::Link(link) => Some(link.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    });
    reading_column((
        reading_title(
            "检查",
            (
                tabs(ui),
                when(
                    move || ui.chapters.with(Vec::is_empty),
                    || quiet("检查写好的正文", Msg::EditChapter(None)),
                ),
            ),
        ),
        when(
            move || problems.with(Vec::is_empty),
            || {
                column()
                    .css(css! { padding: 0 theme(space-xxxl); })
                    .children(body("没有要处理的问题。"))
            },
        ),
        each(problems, identity, move |issue| problem(ui, issue)),
        when(
            move || hints.with(|issues| !issues.is_empty()),
            move || {
                folded(
                    "建议",
                    ui.hints_open,
                    dynamic(links, |links| {
                        (links.len() > 1).then(|| {
                            row_action(
                                format!("全部改为引用 {}", links.len()),
                                Msg::LinkFields(links.clone()),
                            )
                        })
                    }),
                    move || each(hints, identity, hint),
                )
            },
        ),
        when(
            move || kept.with(|issues| !issues.is_empty()),
            move || {
                folded("有意保留", ui.kept_open, (), move || {
                    each(kept, identity, kept_issue)
                })
            },
        ),
    ))
}

/// 内容变了就换一行，避免留着旧的说明。
fn identity(issue: &AuditIssue) -> (String, String, String, Vec<String>) {
    (
        issue.key.clone(),
        issue.title.clone(),
        issue
            .kept
            .iter()
            .chain([&issue.detail])
            .cloned()
            .collect::<String>(),
        issue
            .targets
            .iter()
            .map(|target| target.title.clone())
            .collect(),
    )
}

// ---- 要处理的问题 ----

fn problem(ui: Ui, issue: AuditIssue) -> impl IntoView {
    let (level, color) = match issue.severity {
        AuditSeverity::Conflict => ("冲突", SemanticColorRole::Danger),
        _ => ("提醒", SemanticColorRole::Warning),
    };
    let key = issue.key.clone();
    let open = computed({
        let key = key.clone();
        move || ui.issue_open.with(|open| open.as_ref() == Some(&key))
    });
    column().css(css! { width: 100%; }).children((
        widget(
            ListItem::new("")
                .accessible_name(issue.title.clone())
                .auto_height(true),
        )
        .css(css! { padding: theme(space-xl) theme(space-xxxl); border-radius: theme(radius-md); })
        .on(move |_: &Activate| {
            ui.keeping.set(false);
            ui.issue_open
                .update(|open| *open = (open.as_ref() != Some(&key)).then(|| key.clone()));
        })
        .children(
            row()
                .css(css! { width: 100%; gap: theme(space-xl); align-items: flex-start; })
                .children((
                    column()
                        .css(css! { flex-grow: 1; min-width: 0; })
                        .children(strong(issue.title.clone())),
                    typed(level, TypeRole::Body, color),
                )),
        ),
        dynamic(open, move |open| {
            open.then(|| {
                column()
                    .css(css! { width: 100%; gap: theme(space-xl); padding: 0 theme(space-xxxl) theme(space-xxxl) theme(space-xxxl); })
                    .children((
                        widget(Text::new(issue.detail.clone()).style(reading_style())),
                        solve(ui, &issue),
                    ))
            })
        }),
    ))
}

fn solve(ui: Ui, issue: &AuditIssue) -> impl IntoView {
    let issue = issue.clone();
    dynamic(ui.keeping, move |keeping| {
        if *keeping {
            let key = issue.key.clone();
            keep_form(ui, move |reason| Msg::KeepIssue {
                key: key.clone(),
                reason,
            })
            .into_any()
        } else {
            remedies(ui, &issue).into_any()
        }
    })
}

fn remedies(ui: Ui, issue: &AuditIssue) -> impl IntoView {
    let mut buttons: Vec<AnyView> = match &issue.remedy {
        Remedy::Trust(verdicts) => verdicts
            .iter()
            .map(|verdict| {
                action(
                    format!("以{}为准", shortened(&verdict.claim)),
                    Msg::Resolve(verdict.doubted.clone(), BatchChange::Doubt),
                )
                .into_any()
            })
            .collect(),
        Remedy::Deleted { entity, title } => vec![
            action(
                format!("恢复「{}」", shortened(title)),
                Msg::RestoreObject(entity.clone()),
            )
            .into_any(),
            action(
                "去掉引用",
                Msg::Resolve(entity.clone(), BatchChange::Detach),
            )
            .into_any(),
        ],
        Remedy::Edit | Remedy::Link(_) => Vec::new(),
    };
    if issue.fingerprint.is_some() {
        buttons.push(
            button("都保留")
                .kind(ButtonKind::Subtle)
                .on(move |_: &Activate| {
                    ui.keep_reason.set(String::new());
                    ui.keeping.set(true);
                })
                .into_any(),
        );
    }
    buttons.push(open_target(&issue.targets, ButtonKind::Ghost));
    row()
        .css(css! { width: 100%; gap: theme(space-sm); flex-wrap: wrap; align-items: center; })
        .children(buttons)
}

/// 写下保留的原因，`keep` 得到写好的原因。
pub fn keep_form(ui: Ui, keep: impl Fn(String) -> Msg + Clone + Send + 'static) -> impl IntoView {
    let input = node_ref();
    on_mount(move |cx| {
        let Some(id) = input.get_untracked() else {
            return;
        };
        if let Some(document) = cx.world().document_of(id) {
            let _ = cx.focus_node(document, id);
        }
    });
    let submit = move || keep(ui.keep_reason.get_untracked());
    let confirm = submit.clone();
    row()
        .css(css! { width: 100%; gap: theme(space-sm); flex-wrap: wrap; justify-content: flex-end; align-items: center; })
        .children((
            column().css(css! { flex-grow: 1; min-width: 240px; }).children(
                text_input()
                    .label(Some(Arc::from("保留的原因")))
                    .placeholder(Arc::from("为什么都保留，例如：账册是伪造的"))
                    .model(ui.keep_reason)
                    .width(Some(LengthSpec::Fill))
                    .node_ref(input)
                    .on_cx(move |_, _: &TextSubmitted, cx| {
                        cx.dispatch_program_all(submit());
                    }),
            ),
            button("保留")
                .kind(ButtonKind::Primary)
                .disabled(move || ui.keep_reason.with(|reason| reason.trim().is_empty()))
                .on_cx(move |_, _: &Activate, cx| cx.dispatch_program_all(confirm())),
            button("取消")
                .kind(ButtonKind::Ghost)
                .on(move |_: &Activate| ui.keeping.set(false)),
        ))
}

fn shortened(text: &str) -> String {
    if text.chars().count() <= CLAIM_CHARS {
        return text.into();
    }
    text.chars().take(CLAIM_CHARS).chain(['…']).collect()
}

// ---- 建议和有意保留 ----

fn folded<V: IntoView>(
    name: &'static str,
    open: Signal<bool>,
    tools: impl IntoView,
    rows: impl Fn() -> V + Send + 'static,
) -> impl IntoView {
    column()
        .css(css! { width: 100%; gap: theme(space-sm); padding: theme(space-page) theme(space-xxxl) 0 theme(space-xxxl); })
        .children((
            disclosure_toggle(name, open)
                .trailing(tools)
                .on_toggle(move |next| open.set(next)),
            when(move || open.get(), move || group_block(rows())),
        ))
}

fn hint(issue: AuditIssue) -> impl IntoView {
    let link = match issue.remedy {
        Remedy::Link(link) => Some(row_action("改为引用", Msg::LinkFields(vec![link]))),
        _ => None,
    };
    settings_row(Arc::<str>::from(issue.title))
        .hint(Some(Arc::from(issue.detail + "。")))
        .control(
            row()
                .css(css! { gap: theme(space-xs); align-items: center; })
                .children((link, open_target(&issue.targets, ButtonKind::Subtle))),
        )
}

fn kept_issue(issue: AuditIssue) -> impl IntoView {
    settings_row(Arc::<str>::from(issue.title))
        .hint(issue.kept.map(Arc::from))
        .control(
            row()
                .css(css! { gap: theme(space-xs); align-items: center; })
                .children((
                    row_action("重新提醒", Msg::UnkeepIssue(issue.key)),
                    open_target(&issue.targets, ButtonKind::Subtle),
                )),
        )
}

/// 只有一个对象时直接打开，否则从菜单里选。
fn open_target(targets: &[AuditTarget], kind: ButtonKind) -> AnyView {
    match targets {
        [] => ().into_any(),
        [target] => row_action(
            format!("打开 {}", shortened(&target.title)),
            Msg::Open(target.entity.clone()),
        )
        .kind(kind)
        .into_any(),
        targets => {
            let repeated =
                |title: &str| targets.iter().filter(|other| other.title == title).count() > 1;
            let items: Vec<_> = targets
                .iter()
                .enumerate()
                .map(|(index, target)| {
                    let title = if repeated(&target.title) {
                        format!("{}（第 {} 个）", target.title, index + 1)
                    } else {
                        target.title.clone()
                    };
                    action_menu_item(Arc::<str>::from(title))
                        .on_cx(send::<_, Activate>(Msg::Open(target.entity.clone())))
                })
                .collect();
            widget(
                ActionMenu::new()
                    .picker_trigger(None, "打开")
                    .trigger_kind(kind),
            )
            .children(items)
            .into_any()
        }
    }
}
