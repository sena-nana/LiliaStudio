use nana_ui::{
    css,
    runtime::{
        view::{
            action_menu, action_menu_item, column, computed, divider, each, icon, row, widget,
            IntoView, SidebarFrameElExt, SidebarRowSlotsElExt,
        },
        Activate, Icons, SidebarFrame, SidebarRow, SidebarRowState, SidebarRowTone,
    },
};

use super::{muted, Msg};
use crate::ui::{send, Area, Kind, Ui};
use ameya_core::services::{audit::actionable_count, jobs::AiJob};
use std::sync::Arc;

pub fn sidebar(ui: Ui) -> impl IntoView {
    widget(SidebarFrame::new())
        .top(
            column()
                .css(css! { gap: theme(space-sm); width: 100%; })
                .children((project_menu(ui), search_row())),
        )
        .body(navigation(ui))
        .footer(area_row(ui, Area::Settings, || None))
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
    action_menu(label)
        .trigger(
            row()
                .css(css! { gap: theme(space-md); align-items: center; width: 160px; })
                .children((
                    icon(Icons::Workspace),
                    column()
                        .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                        .children(super::section(move || label.get().to_string())),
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
            action_menu_item("导入项目…").on_cx(send::<_, Activate>(Msg::Import)),
        ))
}

fn search_row() -> impl IntoView {
    widget(SidebarRow::new("搜索与命令").keep_tools(true))
        .leading(icon(Icons::Search))
        .tools(muted("Ctrl K"))
        .on_cx(send::<_, Activate>(Msg::TogglePalette))
}

fn navigation(ui: Ui) -> impl IntoView {
    column()
        .css(css! { gap: theme(space-xxs); width: 100%; })
        .children((
            area_row(ui, Area::Library, || None),
            Kind::ALL
                .map(|kind| kind_row(ui, kind))
                .into_iter()
                .collect::<Vec<_>>(),
            area_row(ui, Area::Graph, || None),
            area_row(ui, Area::Timeline, || None),
            area_row(ui, Area::Audit, move || {
                let count = ui.issues.with(|issues| actionable_count(issues));
                (count > 0).then(|| count.to_string())
            }),
            area_row(ui, Area::Assistant, move || {
                ui.jobs
                    .with(|jobs| jobs.iter().any(AiJob::is_active))
                    .then(|| "运行中".into())
            }),
        ))
}

fn area_row(
    ui: Ui,
    area: Area,
    badge: impl Fn() -> Option<String> + Send + Copy + 'static,
) -> impl IntoView {
    let glyph = match area {
        Area::Library => Icons::Folder,
        Area::Graph => Icons::Nodes,
        Area::Timeline => Icons::Activity,
        Area::Audit => Icons::ShieldCheck,
        Area::Assistant => Icons::Sparkles,
        Area::Settings => Icons::Settings,
    };
    widget(SidebarRow::new(area.label()).keep_tools(true))
        .leading(icon(glyph))
        .bind(move |row| {
            // 资料由下一级的分类行表示当前位置。
            row.state = if ui.area.get() == area && area != Area::Library {
                SidebarRowState::Active
            } else {
                SidebarRowState::Idle
            };
            row.tone = if area == Area::Audit && badge().is_some() {
                SidebarRowTone::Warning
            } else {
                SidebarRowTone::Default
            };
        })
        .tools(muted(move || badge().unwrap_or_default()))
        .on_cx(send::<_, Activate>(Msg::Go(area)))
}

fn kind_row(ui: Ui, kind: Kind) -> impl IntoView {
    let count = move || {
        ui.library.with(|library| match kind {
            Kind::Entry => library.entries.len(),
            Kind::Character => library.characters.len(),
            Kind::Event => library.events.len(),
            Kind::Axiom => library.axioms.len(),
        })
    };
    widget(SidebarRow::new(kind.label()).depth(1).keep_tools(true))
        .bind(move |row| {
            row.state = if ui.area.get() == Area::Library && ui.kind.get() == kind {
                SidebarRowState::Active
            } else {
                SidebarRowState::Idle
            };
        })
        .tools(muted(move || count().to_string()))
        .on_cx(send::<_, Activate>(Msg::ShowKind(kind)))
}
