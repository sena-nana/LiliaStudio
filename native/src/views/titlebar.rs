//! 标题栏：中间是当前位置，右侧是当前页面自己的入口。

use std::sync::Arc;

use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{action_menu_item, computed, divider, dynamic, each, row, when, widget, IntoView},
        ActionMenu, Activate, Icon, IconButton,
    },
    ButtonKind,
};

use super::{object, switcher, tab, untitled, Msg};
use crate::{
    forms::Forms,
    ui::{send, Area, AssistantTab, AuditTab, Kind, Panel, Ui},
};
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
        let chapter = ui
            .chapter_open
            .get()
            .filter(|_| area == Area::Audit && ui.audit_tab.get() == AuditTab::Chapters)
            .and_then(|id| {
                ui.chapters.with(|chapters| {
                    let review = chapters.iter().find(|review| review.chapter.id == id)?;
                    Some(review.chapter.title.clone())
                })
            });
        let back = chapter.is_some().then_some(Msg::CloseChapter);
        steps.push(step(area.label().into(), back));
        steps.extend(chapter.map(|title| step(title, None)));
        return steps;
    }
    let shelf = ui.shelf.get();
    if ui.selection.with(Option::is_none) {
        steps.push(step(shelf.label().into(), None));
        return steps;
    }
    steps.push(step(shelf.label().into(), Some(Msg::ShowShelf(shelf))));
    steps.push(step(path_title(ui), None));
    steps
}

/// 当前对象的名称，还没写时用类型占位。
pub fn path_title(ui: Ui) -> String {
    let title = ui.editing_title();
    if title.trim().is_empty() {
        untitled(&ui.shelf.get())
    } else {
        title.trim().to_string()
    }
}

#[derive(Clone, PartialEq)]
enum Tools {
    None,
    Object(Kind, Option<EntityRef>),
    Assistant,
}

pub fn tools(ui: Ui) -> impl IntoView {
    let shown = computed(move || match ui.area.get() {
        _ if ui.project_id.with(Option::is_none) => Tools::None,
        Area::Library => ui
            .selection
            .with(|selection| {
                let selection = selection.as_ref()?;
                Some(Tools::Object(
                    selection.kind()?,
                    selection.entity().cloned(),
                ))
            })
            .unwrap_or(Tools::None),
        Area::Assistant => Tools::Assistant,
        _ => Tools::None,
    });
    dynamic(shown, move |tools| match tools {
        Tools::None => ().into_any(),
        Tools::Object(kind, entity) => object_tools(ui, *kind, entity.clone()).into_any(),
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

fn object_tools(ui: Ui, kind: Kind, entity: Option<EntityRef>) -> impl IntoView {
    let docks = entity.is_some().then(|| {
        (
            toggle(ui, Panel::History, tabler::HISTORY, "修改历史"),
            toggle(ui, Panel::Assistant, tabler::SPARKLES, "问助手"),
        )
    });
    let missing = computed(move || {
        ui.passages.with(|shown| {
            Forms::blank(0)
                .passages(kind)
                .into_iter()
                .map(|(name, _)| name)
                .filter(|name| !shown.contains(name))
                .collect::<Vec<_>>()
        })
    });
    let about = entity.map(|entity| {
        // 看的是从前时，关系和经历只读。
        let editable = move || !(object::follows_time(kind) && ui.as_of().is_some());
        (
            when(editable, move || {
                (
                    action_menu_item("添加关系")
                        .on_cx(send::<_, Activate>(Msg::EditRelation(None))),
                    (kind != Kind::Axiom).then(|| {
                        action_menu_item("记录变化")
                            .on_cx(send::<_, Activate>(Msg::EditChange(None)))
                    }),
                    divider(),
                )
            }),
            action_menu_item("在图谱中查看").on_cx(send::<_, Activate>(Msg::ShowInGraph(entity))),
            action_menu_item("删除").on_cx(send::<_, Activate>(Msg::Delete)),
        )
    });
    row()
        .css(css! { gap: theme(space-xxs); align-items: center; })
        .children((
            object::follows_time(kind).then(|| super::as_of(ui)),
            docks,
            widget(
                ActionMenu::new()
                    .trigger_icon(tabler::DOTS, "更多操作")
                    .trigger_kind(ButtonKind::Ghost),
            )
            .children((
                action_menu_item("属性")
                    .active(ui.details_open)
                    .on_cx(send::<_, Activate>(Msg::ToggleDetails)),
                each(
                    missing,
                    |name| *name,
                    |name| {
                        action_menu_item(Arc::<str>::from(format!("添加{name}"))).on_cx(send::<
                            _,
                            Activate,
                        >(
                            Msg::AddPassage(name),
                        ))
                    },
                ),
                about,
            )),
        ))
}

/// 打开或收起右侧面板的入口。
fn toggle(ui: Ui, panel: Panel, icon: Icon, label: &'static str) -> impl IntoView {
    widget(IconButton::new(icon, label).with_tooltip(label))
        .selected(move || ui.panel.get() == Some(panel))
        .on_cx(send::<_, Activate>(Msg::TogglePanel(panel)))
}
