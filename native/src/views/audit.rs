use std::sync::Arc;

use ameya_core::services::audit::{AuditIssue, AuditSeverity};
use nana_ui::{
    css,
    runtime::{
        view::{column, each, empty_state, row, status_badge, when, IntoView},
        Icons, StatusTone,
    },
};

use super::{action, body, card, centered, muted, page_header, scroll, section, Msg};
use crate::ui::Ui;

pub fn page(ui: Ui) -> impl IntoView {
    let empty = move || ui.issues.with(Vec::is_empty);
    let count = move |severity: AuditSeverity| {
        ui.issues.with(|issues| {
            issues
                .iter()
                .filter(|issue| issue.severity == severity)
                .count()
        })
    };
    column().css(css! { width: 100%; height: 100%; }).children((
        page_header(
            "审计",
            muted(move || {
                format!(
                    "{} 处冲突 · {} 处提醒 · {} 条建议",
                    count(AuditSeverity::Conflict),
                    count(AuditSeverity::Warning),
                    count(AuditSeverity::Hint)
                )
            }),
        ),
        when(empty, || {
            centered(
                empty_state("没有发现问题")
                    .message(Some(Arc::from(
                        "规则冲突、断开的引用和未补全的设定会自动出现在这里，修改保存后立即重新检查。",
                    )))
                    .icon(Icons::ShieldCheck),
            )
        }),
        when(
            move || !empty(),
            move || {
                scroll(
                    column()
                        .css(css! { padding: theme(space-xxxl) theme(space-page) theme(space-page) theme(space-page); width: 100%; max-width: 860px; })
                        .children(each(
                            ui.issues,
                            |issue| {
                                let targets: Vec<_> = issue
                                    .targets
                                    .iter()
                                    .map(|target| (target.entity.clone(), target.title.clone()))
                                    .collect();
                                (issue.key.clone(), issue.title.clone(), issue.detail.clone(), targets)
                            },
                            issue_row,
                        ).gap(8)),
                )
            },
        ),
    ))
}

fn issue_row(issue: AuditIssue) -> impl IntoView {
    let (label, tone) = match issue.severity {
        AuditSeverity::Conflict => ("冲突", StatusTone::Danger),
        AuditSeverity::Warning => ("提醒", StatusTone::Warning),
        AuditSeverity::Hint => ("建议", StatusTone::Neutral),
    };
    let suggestions: Vec<_> = issue
        .suggestions
        .into_iter()
        .map(|suggestion| muted(format!("· {suggestion}")))
        .collect();
    let targets: Vec<_> = issue
        .targets
        .into_iter()
        .map(|target| action(format!("打开 {}", target.title), Msg::Open(target.entity)))
        .collect();
    card(column().css(css! { gap: theme(space-sm); width: 100%; }).children((
            row()
                .css(css! { gap: theme(space-md); align-items: center; width: 100%; })
                .children((status_badge(label).tone(tone), section(issue.title))),
            body(issue.detail),
            column()
                .css(css! { gap: theme(space-xxs); width: 100%; })
                .children(suggestions),
            row()
                .css(css! { gap: theme(space-md); flex-wrap: wrap; width: 100%; padding-top: theme(space-xs); })
                .children(targets),
        )))
}
