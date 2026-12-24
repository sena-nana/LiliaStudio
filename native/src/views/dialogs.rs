use std::sync::Arc;

use ameya_core::studio::ImportSource;
use nana_ui::{
    css,
    runtime::{
        view::{button, column, text_input, widget, IntoView, StorePath},
        Activate, ConfirmDialog, ConfirmIntent, Dialog, DialogToggled, LengthSpec, OverlayHost,
        PositionSpec, TextSubmitted,
    },
    ButtonKind,
};

use super::{action, area_field, buttons, field, long_input, muted, primary, Msg};
use crate::{
    forms::ProjectFormStoreFields,
    ui::{send, Ui},
};

pub fn layer(ui: Ui) -> impl IntoView {
    let mut overlay = OverlayHost::new();
    let layout = Arc::make_mut(&mut overlay.style.layout);
    layout.position = PositionSpec::Fixed;
    layout.offset_left = Some(LengthSpec::Px(0.0));
    layout.offset_top = Some(LengthSpec::Px(0.0));
    layout.width = Some(LengthSpec::Percent(100.0));
    layout.height = Some(LengthSpec::Percent(100.0));
    widget(overlay).children((
        super::search::dialog(ui),
        super::note::dialog(ui),
        project(ui),
        import(ui),
        super::chapters::dialog(ui),
        confirming(ui),
    ))
}

fn project(ui: Ui) -> impl IntoView {
    let form = ui.project_form;
    widget(Dialog::new("项目"))
        .open(ui.project_dialog)
        .on_cx(|_, event: &DialogToggled, cx| {
            if !event.open {
                cx.dispatch_program_all(Msg::CloseProjectDialog);
            }
        })
        .body(
            column()
                .css(css! { gap: theme(space-xl); width: 100%; })
                .children((
                    field(
                        "名称",
                        text_input()
                            .label(Some(Arc::from("名称")))
                            .placeholder(Arc::from("例如：北境纪事"))
                            .model(form.name())
                            .width(Some(LengthSpec::Fill))
                            .on_cx(send::<_, TextSubmitted>(Msg::SaveProject)),
                    ),
                    area_field("简介", "这个世界讲什么", 3, form.description()),
                )),
        )
        .footer(buttons().children((
            action("取消", Msg::CloseProjectDialog),
            primary(
                move || {
                    if form.id().with(Option::is_some) {
                        "保存"
                    } else {
                        "创建"
                    }
                    .to_string()
                },
                Msg::SaveProject,
            ),
        )))
}

fn import(ui: Ui) -> impl IntoView {
    widget(Dialog::new("导入设定"))
        .open(ui.import_dialog)
        .on_cx(|_, event: &DialogToggled, cx| {
            if !event.open {
                cx.dispatch_program_all(Msg::CloseImport);
            }
        })
        .body(
            column()
                .css(css! { gap: theme(space-xl); width: 100%; })
                .children((
                    long_input(
                        "旧设定",
                        "粘贴旧设定，或者选择 Markdown、文本、Word 文件",
                        8,
                        ui.import_text,
                    ),
                    muted("按标题拆成条目，由你确认后才加入资料。"),
                )),
        )
        .footer(
            buttons().children((
                action("选择文件…", Msg::PickDocuments),
                button("导入")
                    .kind(ButtonKind::Primary)
                    .disabled(move || ui.import_text.with(|text| text.trim().is_empty()))
                    .on_cx(move |_, _: &Activate, cx| {
                        let text = ui.import_text.get_untracked();
                        cx.dispatch_program_all(Msg::ImportSettings(ImportSource::Text(text)));
                    }),
            )),
        )
}

fn confirming(ui: Ui) -> impl IntoView {
    widget(ConfirmDialog::new("", ""))
        .bind(move |dialog| {
            if let Some(confirmation) = ui.confirmation.get() {
                dialog.title = confirmation.title.into();
                dialog.message = confirmation.detail.into_owned().into();
            }
        })
        .open(ui.confirming)
        .on_cx(|_, event: &DialogToggled, cx| {
            if !event.open {
                cx.dispatch_program_all(Msg::Confirm(false));
            }
        })
        // 弹窗把选择发给自己，两个按钮收不到点击。
        .on_cx(|_, intent: &ConfirmIntent, cx| {
            let accepted = matches!(intent, ConfirmIntent::Confirm { .. });
            cx.dispatch_program_all(Msg::Confirm(accepted));
        })
        .cancel(button("取消"))
        .confirm(
            button(move || {
                ui.confirmation
                    .get()
                    .map_or_else(String::new, |confirmation| confirmation.action.into())
            })
            .bind(move |button| {
                let danger = ui.confirmation.get().is_none_or(|asked| asked.danger);
                button.kind = if danger {
                    ButtonKind::Danger
                } else {
                    ButtonKind::Primary
                };
            }),
        )
}
