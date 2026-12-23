use std::sync::Arc;

use nana_ui::{
    css,
    runtime::{
        view::{button, column, text_input, widget, EntityRef, IntoView, StorePath},
        ConfirmDialog, ConfirmIntent, Dialog, DialogToggled, LengthSpec, OverlayHost, PositionSpec,
        TextSubmitted,
    },
    ButtonKind,
};

use super::{action, area_field, buttons, field, muted, primary, Msg};
use crate::{
    forms::ProjectFormStoreFields,
    message::LeaveChoice,
    ui::{send, Ui},
};

pub fn layer(ui: Ui, host: EntityRef<OverlayHost>) -> impl IntoView {
    let mut overlay = OverlayHost::new();
    let layout = Arc::make_mut(&mut overlay.style.layout);
    layout.position = PositionSpec::Fixed;
    layout.offset_left = Some(LengthSpec::Px(0.0));
    layout.offset_top = Some(LengthSpec::Px(0.0));
    layout.width = Some(LengthSpec::Percent(100.0));
    layout.height = Some(LengthSpec::Percent(100.0));
    widget(overlay)
        .entity_ref(host)
        .children((project(ui), leaving(ui), confirming(ui)))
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

fn leaving(ui: Ui) -> impl IntoView {
    widget(Dialog::new("有未保存的修改"))
        .open(ui.leaving)
        .on_cx(|_, event: &DialogToggled, cx| {
            if !event.open {
                cx.dispatch_program_all(Msg::Leave(LeaveChoice::Stay));
            }
        })
        .body(column().css(css! { width: 100%; }).children(muted(move || {
            let title = ui.editing_title();
            let title = title.trim();
            if title.is_empty() {
                "当前内容还没有保存，离开后会丢失。".into()
            } else {
                format!("「{title}」的修改还没有保存，离开后会丢失。")
            }
        })))
        .footer(buttons().children((
            action("取消", Msg::Leave(LeaveChoice::Stay)),
            action("放弃修改", Msg::Leave(LeaveChoice::Discard)),
            primary("保存并继续", Msg::Leave(LeaveChoice::Save)),
        )))
}

fn confirming(ui: Ui) -> impl IntoView {
    widget(ConfirmDialog::new("", ""))
        .bind(move |dialog| {
            if let Some(confirmation) = ui.confirmation.get() {
                dialog.title = confirmation.title.into();
                dialog.message = confirmation.detail.into();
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
            .kind(ButtonKind::Danger),
        )
}
