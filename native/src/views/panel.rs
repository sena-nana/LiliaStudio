//! 右侧停靠面板：显示与主区当前内容有关的细节，主区保持不动。

use nana_ui::{
    css,
    runtime::view::{column, computed, dynamic, heading_row, heading_tools, IntoView},
    runtime::Icons,
};

use super::{assistant, chapters, graph, history, scroll, section, settings, tool, Msg};
use crate::ui::{Docked, Panel, Ui};

pub fn panel(ui: Ui) -> impl IntoView {
    let docked = computed(move || ui.docked());
    dynamic(docked, move |docked| {
        let docked = docked.clone()?;
        let header = docked.clone();
        Some(
            column()
                .css(css! { width: 100%; height: 100%; })
                .children((
                    heading_row(
                        section(move || name(&header))
                            .css(css! { padding: 0 theme(space-xl); }),
                        heading_tools(tool(Icons::Close, "关闭面板", Msg::ClosePanel)).inline(),
                    )
                    .css(css! { height: 44px; flex-shrink: 0; width: 100%; padding: 0 theme(space-xxxl); }),
                    column()
                        .css(css! { width: 100%; flex-grow: 1; flex-basis: 0; min-height: 0; })
                        .children(content(ui, docked)),
                )),
        )
    })
    .grow()
}

fn name(docked: &Docked) -> String {
    match docked {
        Docked::Object(Panel::History, _) => "修改历史",
        Docked::Object(Panel::Assistant, _) => "助手",
        Docked::Node(_) => "对象",
        Docked::Job(_) => "任务",
        Docked::Finding(_) => "与设定矛盾",
        Docked::Template => "编辑模板",
    }
    .into()
}

fn content(ui: Ui, docked: Docked) -> impl IntoView {
    match docked {
        Docked::Object(Panel::Assistant, entity) => assistant::beside(ui, entity).into_any(),
        Docked::Object(Panel::History, _) => sections(history::history(ui)).into_any(),
        Docked::Node(entity) => sections(graph::node(ui, entity)).into_any(),
        Docked::Job(id) => sections(assistant::job(ui, id)).into_any(),
        Docked::Finding(id) => sections(chapters::finding(ui, id)).into_any(),
        Docked::Template => settings::template_editor(ui).into_any(),
    }
}

/// 面板里的各组内容，整体滚动。
fn sections(content: impl IntoView) -> impl IntoView {
    scroll(
        column()
            .css(css! { width: 100%; gap: theme(space-xxxl); padding: theme(space-xs) theme(space-xxxl) theme(space-page) theme(space-xxxl); })
            .children(content),
    )
}
