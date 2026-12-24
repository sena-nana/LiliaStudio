//! 右侧面板里的修改历史：每次改了什么，选中后看到当时的内容并恢复。

use nana_ui::{
    css,
    runtime::{
        view::{column, each, row, signal, when, IntoView},
        Activate,
    },
    theme::space,
};

use super::{action, body, captioned, list_row, muted, time, Msg};
use crate::ui::Ui;

pub fn history(ui: Ui) -> impl IntoView {
    let opened = signal(None::<String>);
    (
        when(
            move || ui.versions.with(Vec::is_empty),
            || muted("还没有修改过。保存修改后，之前的内容会留在这里。"),
        ),
        each(ui.versions, Clone::clone, move |version| {
            let changed = match (version.restored, version.changed.is_empty()) {
                (true, _) => "恢复了旧版本".to_string(),
                (false, true) => "最初的内容".to_string(),
                (false, false) => format!("改了{}", version.changed.join("、")),
            };
            let id = version.id.clone();
            let open = move || opened.with(|opened| opened.as_ref() == Some(&id));
            let selected = open.clone();
            let toggled = version.id.clone();
            column()
                .css(css! { width: 100%; gap: theme(space-md); })
                .children((
                    list_row(changed)
                        .detail(time(&version.created_at))
                        .selected(selected)
                        .on(move |_: &Activate| {
                            opened.update(|opened| {
                                *opened = (opened.as_ref() != Some(&toggled))
                                    .then(|| toggled.clone());
                            });
                        }),
                    when(open, move || {
                        let restore = action("恢复到这一版", Msg::RestoreVersion(version.id.clone()));
                        let differs = version.differs.clone();
                        column()
                            .css(css! { width: 100%; gap: theme(space-xl); padding: 0 0 theme(space-md) 0; })
                            .children(if differs.is_empty() {
                                row()
                                    .css(css! { padding: 0 theme(space-xl); })
                                    .children(muted("和现在的内容相同。"))
                                    .into_any()
                            } else {
                                (
                                    differs
                                        .into_iter()
                                        .map(|(label, text)| {
                                            let text = if text.is_empty() {
                                                "当时没有填写".into()
                                            } else {
                                                text
                                            };
                                            captioned(
                                                label,
                                                (),
                                                row()
                                                    .css(css! { width: 100%; padding: 0 theme(space-xl); })
                                                    .children(body(text)),
                                            )
                                        })
                                        .collect::<Vec<_>>(),
                                    row()
                                        .css(css! { padding: 0 theme(space-xl); })
                                        .children(restore),
                                )
                                    .into_any()
                            })
                    }),
                ))
        })
        .gap(space::XXS),
    )
}
