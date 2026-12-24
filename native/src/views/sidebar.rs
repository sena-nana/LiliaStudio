//! 侧栏：项目、四个跨资料的视角、各类资料；进入设置后整体换成设置目录。

use std::sync::Arc;

use ameya_core::services::{audit::actionable_count, jobs::AiJob};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            action_menu_item, column, computed, divider, dynamic, each, icon, row, when, widget,
            IntoView, SidebarFrameElExt, SidebarRowSlotsElExt,
        },
        ActionMenu, Activate, Icons, LengthSpec, NodeStyle, SemanticColorRole, SidebarFrame,
        SidebarRow, SidebarRowIcon, SidebarRowState, SidebarRowTone, Text,
    },
    shell::{SettingsBack, SettingsSidebar, SettingsTabSelected},
    theme::{space, TypeRole},
};

use super::{muted, settings, Msg};
use crate::ui::{send, Area, SettingsPage, Shelf, Ui};

pub fn sidebar(ui: Ui) -> impl IntoView {
    let in_settings = computed(move || ui.area.get() == Area::Settings);
    let working = move || !in_settings.get();
    widget(SidebarFrame::new())
        .top(when(working, move || {
            column()
                .css(css! { gap: theme(space-sm); width: 100%; })
                .children((project_menu(ui), lenses(ui)))
        }))
        .body(dynamic(in_settings, move |settings| {
            if *settings {
                settings_directory(ui).into_any()
            } else {
                library(ui).into_any()
            }
        }))
        .footer(when(working, move || {
            column()
                .css(css! { gap: theme(space-lg); width: 100%; })
                .children((divider(), area_row(ui, Area::Settings, || None)))
        }))
}

fn project_menu(ui: Ui) -> impl IntoView {
    let label = computed(move || {
        let id = ui.project_id.get();
        ui.projects.with(|projects| {
            projects
                .iter()
                .find(|project| Some(&project.id) == id.as_ref())
                .map_or_else(
                    || Arc::from("选择项目"),
                    |project| Arc::from(project.name.as_str()),
                )
        })
    });
    let has_project = move || ui.project_id.with(Option::is_some);
    let projects = computed(move || {
        ui.projects.with(|projects| {
            projects
                .iter()
                .map(|project| (project.id.clone(), project.name.clone()))
                .collect::<Vec<_>>()
        })
    });
    let mut wide = NodeStyle::default();
    wide.layout_mut().width = Some(LengthSpec::Fill);
    widget(ActionMenu::new().trigger_style(wide))
        .label(label)
        .trigger(
            row()
                .css(css! { gap: theme(space-md); align-items: center; width: 100%; })
                .children((
                    column()
                        .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                        .children(
                            widget(
                                Text::new("")
                                    .role(TypeRole::Section)
                                    .color(SemanticColorRole::Text)
                                    .truncating(),
                            )
                            .value(move || label.get().to_string()),
                        ),
                    icon(Icons::ChevronDown),
                )),
        )
        .children((
            each(
                projects,
                |project| project.clone(),
                move |(id, name)| {
                    let current = id.clone();
                    action_menu_item(Arc::<str>::from(name))
                        .active(move || ui.project_id.with(|open| open.as_ref() == Some(&current)))
                        .on_cx(send::<_, Activate>(Msg::SelectProject(id)))
                },
            ),
            divider(),
            action_menu_item("新建项目…")
                .on_cx(send::<_, Activate>(Msg::EditProject { create: true })),
            action_menu_item("编辑当前项目…")
                .disabled(move || !has_project())
                .on_cx(send::<_, Activate>(Msg::EditProject { create: false })),
            action_menu_item("归档当前项目")
                .disabled(move || !has_project())
                .on_cx(send::<_, Activate>(Msg::ArchiveProject)),
            action_menu_item("导入设定…").on_cx(send::<_, Activate>(Msg::OpenImport)),
            action_menu_item("导入项目…").on_cx(send::<_, Activate>(Msg::Import)),
        ))
}

fn lenses(ui: Ui) -> impl IntoView {
    column()
        .css(css! { gap: theme(space-xxs); width: 100%; })
        .children((
            widget(SidebarRow::new("搜索与命令").keep_tools(true))
                .leading(widget(SidebarRowIcon::new(tabler::SEARCH)))
                .tools(muted("Ctrl K"))
                .on_cx(send::<_, Activate>(Msg::ToggleSearch)),
            widget(SidebarRow::new("记一笔").keep_tools(true))
                .leading(widget(SidebarRowIcon::new(tabler::PENCIL)))
                .tools(muted("Ctrl N"))
                .on_cx(send::<_, Activate>(Msg::ToggleNote)),
            Area::LENSES
                .map(|area| {
                    area_row(ui, area, move || match area {
                        Area::Audit => {
                            let count = ui.issues.with(|issues| actionable_count(issues));
                            (count > 0).then(|| count.to_string())
                        }
                        Area::Assistant => ui
                            .jobs
                            .with(|jobs| jobs.iter().any(AiJob::is_active))
                            .then(|| "运行中".into()),
                        _ => None,
                    })
                })
                .into_iter()
                .collect::<Vec<_>>(),
        ))
}

fn area_row(
    ui: Ui,
    area: Area,
    badge: impl Fn() -> Option<String> + Send + Copy + 'static,
) -> impl IntoView {
    widget(SidebarRow::new(area.label()).keep_tools(true))
        .leading(widget(SidebarRowIcon::new(area.icon())))
        .bind(move |row| {
            row.state = active(ui.area.get() == area);
            row.tone = if area == Area::Audit && badge().is_some() {
                SidebarRowTone::Warning
            } else {
                SidebarRowTone::Default
            };
        })
        .tools(muted(move || badge().unwrap_or_default()))
        .on_cx(send::<_, Activate>(Msg::Go(area)))
}

pub fn active(active: bool) -> SidebarRowState {
    if active {
        SidebarRowState::Active
    } else {
        SidebarRowState::Idle
    }
}

// ---- 资料 ----

fn library(ui: Ui) -> impl IntoView {
    let shelves = computed(move || {
        if ui.project_id.with(Option::is_none) {
            Vec::new()
        } else {
            ui.library.with(Shelf::all)
        }
    });
    each(shelves, Shelf::clone, move |shelf| {
        let current = shelf.clone();
        widget(SidebarRow::new(shelf.label()))
            .bind(move |row| {
                row.state = active(
                    ui.area.get() == Area::Library && ui.shelf.with(|open| *open == current),
                );
            })
            .on_cx(send::<_, Activate>(Msg::ShowShelf(shelf)))
    })
    .gap(space::XXS)
}

// ---- 设置目录 ----

fn settings_directory(ui: Ui) -> impl IntoView {
    let page = ui.settings_page;
    widget(SettingsSidebar::new(
        settings::model(),
        settings::state(page.get_untracked()),
    ))
    .bind(move |sidebar| sidebar.state = settings::state(page.get()))
    .on_cx(|_, _: &SettingsBack, cx| cx.dispatch_program_all(Msg::LeaveSettings))
    .on_cx(|_, event: &SettingsTabSelected, cx| {
        if let Some(page) = SettingsPage::from_slug(event.tab.as_str()) {
            cx.dispatch_program_all(Msg::OpenSettings(page));
        }
    })
}
