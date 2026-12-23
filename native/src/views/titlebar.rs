//! 标题栏：中间是当前位置，右侧是当前页面自己的入口。

use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{action_menu_item, computed, divider, dynamic, row, widget, IntoView},
        ActionMenu, Activate, Icon, IconButton,
    },
};

use super::{switcher, tab, Msg};
use crate::ui::{send, Area, AssistantTab, Kind, Panel, Selection, Ui};
use ameya_core::domain::relation::EntityRef;

pub struct Step {
    pub label: String,
    pub target: Option<Msg>,
}

/// 从项目到当前内容的路径，最后一段是当前位置。
pub fn path(ui: Ui) -> Vec<Step> {
    let step = |label: String, target: Option<Msg>| Step { label, target };
    let area = ui.area.get();
    if area == Area::Settings {
        return vec![
            step(area.label().into(), None),
            step(ui.settings_page.get().label().into(), None),
        ];
    }
    let Some(project) = ui.project_id.with(|id| {
        ui.projects.with(|projects| {
            projects
                .iter()
                .find(|project| Some(&project.id) == id.as_ref())
                .map(|project| project.name.clone())
        })
    }) else {
        return vec![step("Ameya".into(), None)];
    };
    let mut steps = vec![step(project, None)];
    if area != Area::Library {
        steps.push(step(area.label().into(), None));
        return steps;
    }
    let kind = ui.kind.get();
    if ui.selection.with(Option::is_none) {
        steps.push(step(kind.label().into(), None));
        return steps;
    }
    steps.push(step(kind.label().into(), Some(Msg::ShowKind(kind))));
    steps.push(step(object_title(ui, kind), None));
    steps
}

/// 正在编辑的名称，还没写时用类型占位。
pub fn object_title(ui: Ui, kind: Kind) -> String {
    let title = ui.editing_title();
    if title.trim().is_empty() {
        format!("未命名{}", kind.label())
    } else {
        title.trim().to_string()
    }
}

#[derive(Clone, PartialEq)]
enum Tools {
    None,
    Object(EntityRef),
    Assistant,
}

pub fn tools(ui: Ui) -> impl IntoView {
    let shown = computed(move || match ui.area.get() {
        _ if ui.project_id.with(Option::is_none) => Tools::None,
        Area::Library => ui
            .selection
            .with(|selection| selection.as_ref().and_then(Selection::entity).cloned())
            .map_or(Tools::None, Tools::Object),
        Area::Assistant => Tools::Assistant,
        _ => Tools::None,
    });
    dynamic(shown, move |tools| match tools {
        Tools::None => ().into_any(),
        Tools::Object(entity) => object_tools(ui, entity.clone()).into_any(),
        Tools::Assistant => switcher(
            "助手模式",
            [
                tab(AssistantTab::Chat, tabler::MESSAGE_CIRCLE, "对话"),
                tab(AssistantTab::Simulation, tabler::GIT_BRANCH, "推演"),
                tab(AssistantTab::Jobs, tabler::HISTORY, "任务记录"),
            ],
            ui.assistant_tab,
            move |tab| ui.assistant_tab.set(tab),
        )
        .into_any(),
    })
}

fn object_tools(ui: Ui, entity: EntityRef) -> impl IntoView {
    let growth = (Kind::of(&entity) == Some(Kind::Character))
        .then(|| toggle(ui, Panel::Growth, tabler::TRENDING_UP, "成长"));
    row()
        .css(css! { gap: theme(space-xxs); align-items: center; })
        .children((
            toggle(ui, Panel::Relations, tabler::AFFILIATE, "关系"),
            growth,
            toggle(ui, Panel::Assistant, tabler::SPARKLES, "问助手"),
            widget(ActionMenu::new().trigger_icon(tabler::DOTS, "更多操作")).children((
                action_menu_item("修改历史")
                    .on_cx(send::<_, Activate>(Msg::TogglePanel(Panel::History))),
                action_menu_item("在图谱中查看")
                    .on_cx(send::<_, Activate>(Msg::ShowInGraph(entity))),
                divider(),
                action_menu_item("删除").on_cx(send::<_, Activate>(Msg::Delete)),
            )),
        ))
}

/// 打开或收起右侧面板的入口。
fn toggle(ui: Ui, panel: Panel, icon: Icon, label: &'static str) -> impl IntoView {
    widget(IconButton::new(icon, label).with_tooltip(label))
        .selected(move || ui.panel.get() == Some(panel))
        .on_cx(send::<_, Activate>(Msg::TogglePanel(panel)))
}
