//! 审计：按严重程度分组列出问题，每条都能直接打开相关对象。

use std::sync::Arc;

use ameya_core::services::audit::{AuditIssue, AuditSeverity};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            action_menu_item, column, computed, dynamic, each, empty_state, row, settings_row,
            when, widget, IntoView, SettingsRowElExt,
        },
        ActionMenu, Activate, PopoverAlignment,
    },
    ButtonKind,
};

use super::{centered, group, page_column, page_title, row_action, Msg};
use crate::ui::{send, Ui};

const LEVELS: [(AuditSeverity, &str); 3] = [
    (AuditSeverity::Conflict, "冲突"),
    (AuditSeverity::Warning, "提醒"),
    (AuditSeverity::Hint, "建议"),
];

pub fn page(ui: Ui) -> impl IntoView {
    let empty = move || ui.issues.with(Vec::is_empty);
    column().css(css! { width: 100%; height: 100%; }).children((
        when(empty, || {
            centered(
                empty_state("没有发现问题")
                    .message(Some(Arc::from(
                        "规则冲突、断开的引用和未补全的设定会出现在这里，保存后立即重新检查。",
                    )))
                    .icon(tabler::SHIELD_CHECK),
            )
        }),
        when(
            move || !empty(),
            move || {
                page_column((
                    page_title("审计", ()),
                    LEVELS
                        .map(|(severity, name)| level(ui, severity, name))
                        .into_iter()
                        .collect::<Vec<_>>(),
                ))
            },
        )
        .grow(),
    ))
}

fn level(ui: Ui, severity: AuditSeverity, name: &'static str) -> impl IntoView {
    let issues = computed(move || {
        ui.issues.with(|issues| {
            issues
                .iter()
                .filter(|issue| issue.severity == severity)
                .cloned()
                .collect::<Vec<AuditIssue>>()
        })
    });
    let links = computed(move || {
        issues.with(|issues| {
            issues
                .iter()
                .filter_map(|issue| issue.link.clone())
                .collect::<Vec<_>>()
        })
    });
    when(
        move || issues.with(|issues| !issues.is_empty()),
        move || {
            group(
                move || format!("{name} {}", issues.with(Vec::len)),
                dynamic(links, |links| {
                    (links.len() > 1).then(|| {
                        row_action(
                            format!("全部改为引用 {}", links.len()),
                            Msg::LinkFields(links.clone()),
                        )
                    })
                }),
                each(
                    issues,
                    |issue| {
                        let targets: Vec<_> = issue
                            .targets
                            .iter()
                            .map(|target| (target.entity.clone(), target.title.clone()))
                            .collect();
                        (
                            issue.key.clone(),
                            issue.title.clone(),
                            issue.detail.clone(),
                            targets,
                        )
                    },
                    issue,
                ),
            )
        },
    )
}

fn issue(issue: AuditIssue) -> impl IntoView {
    let hint = std::iter::once(issue.detail)
        .chain(issue.suggestions)
        .filter(|line| !line.is_empty())
        .map(|line| {
            if line.ends_with('。') {
                line
            } else {
                line + "。"
            }
        })
        .collect::<String>();
    let mut targets = issue.targets;
    let open = match targets.len() {
        0 => ().into_any(),
        1 => {
            let target = targets.remove(0);
            row_action(format!("打开 {}", target.title), Msg::Open(target.entity)).into_any()
        }
        _ => widget(
            ActionMenu::new()
                .picker_trigger(None, "打开")
                .trigger_kind(ButtonKind::Subtle)
                .alignment(PopoverAlignment::End),
        )
        .children(
            targets
                .into_iter()
                .map(|target| {
                    action_menu_item(Arc::<str>::from(target.title))
                        .on_cx(send::<_, Activate>(Msg::Open(target.entity)))
                })
                .collect::<Vec<_>>(),
        )
        .into_any(),
    };
    settings_row(Arc::<str>::from(issue.title))
        .hint((!hint.is_empty()).then(|| Arc::from(hint)))
        .control(
            row()
                .css(css! { gap: theme(space-xs); align-items: center; })
                .children((
                    issue
                        .link
                        .map(|link| row_action("改为引用", Msg::LinkFields(vec![link]))),
                    open,
                )),
        )
}
