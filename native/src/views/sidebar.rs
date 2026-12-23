//! 侧栏：项目、四个跨资料的视角、资料树；进入设置后整体换成设置目录。

use std::sync::Arc;

use ameya_core::services::{audit::actionable_count, jobs::AiJob};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{
            action_menu_item, column, computed, divider, dynamic, each, each_virtual, icon, row,
            when, widget, AnyView, IntoView, SidebarFrameElExt, SidebarRowSlotsElExt,
        },
        ActionMenu, Activate, Icons, LengthSpec, NodeStyle, RowToolsRest, SemanticColorRole,
        SidebarFrame, SidebarRow, SidebarRowIcon, SidebarRowState, SidebarRowTone, Text,
    },
    shell::{sidebar_row_tool_button, SettingsBack, SettingsSidebar, SettingsTabSelected},
    theme::{SpacingStep, TypeRole},
};

use super::{muted, settings, Msg};
use crate::ui::{objects, send, Area, Kind, Selection, SettingsPage, Ui};
use ameya_core::domain::relation::EntityRef;

/// 资料行的估算高度，实际高度由布局测量。
const ROW_HEIGHT: f32 = 30.0;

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
                .on_cx(send::<_, Activate>(Msg::TogglePalette)),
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

fn active(active: bool) -> SidebarRowState {
    if active {
        SidebarRowState::Active
    } else {
        SidebarRowState::Idle
    }
}

// ---- 资料树 ----

#[derive(Clone, PartialEq, Eq, Hash)]
enum Leaf {
    Folder(Kind),
    Object(EntityRef, String),
    Empty(Kind),
}

fn library(ui: Ui) -> impl IntoView {
    let rows =
        computed(move || {
            if ui.project_id.with(Option::is_none) {
                return Vec::new();
            }
            let collapsed = ui.collapsed.get();
            let objects = ui.library.with(objects);
            Kind::ALL
                .into_iter()
                .flat_map(|kind| {
                    let mut rows = vec![Leaf::Folder(kind)];
                    if !collapsed.contains(&kind) {
                        rows.extend(objects.iter().filter(|object| object.kind == kind).map(
                            |object| Leaf::Object(object.entity.clone(), object.title.clone()),
                        ));
                        if rows.len() == 1 {
                            rows.push(Leaf::Empty(kind));
                        }
                    }
                    rows
                })
                .collect::<Vec<_>>()
        });
    each_virtual(rows, Leaf::clone, ROW_HEIGHT, move |leaf| match leaf {
        Leaf::Folder(kind) => folder(ui, kind),
        Leaf::Object(entity, title) => object(ui, entity, title),
        Leaf::Empty(kind) => row()
            .css(css! { padding: theme(space-xs) 0 theme(space-xs) theme(space-page); })
            .children(muted(format!("还没有{}", kind.label())))
            .into_any(),
    })
    .within_nearest_scroll()
    .measured()
    .gap_step(SpacingStep::Xxs)
}

fn folder(ui: Ui, kind: Kind) -> AnyView {
    let count = move || {
        ui.library.with(|library| match kind {
            Kind::Entry => library.entries.len(),
            Kind::Character => library.characters.len(),
            Kind::Event => library.events.len(),
            Kind::Axiom => library.axioms.len(),
        })
    };
    let closed = computed(move || ui.collapsed.with(|kinds| kinds.contains(&kind)));
    let chevron = widget(sidebar_row_tool_button(Icons::ChevronDown, "收起"))
        .bind(move |button| {
            let (icon, verb) = if closed.get() {
                (Icons::ChevronRight, "展开")
            } else {
                (Icons::ChevronDown, "收起")
            };
            button.icon = icon;
            button.label = Arc::from(format!("{verb}{}", kind.label()));
        })
        .on_cx(send::<_, Activate>(Msg::ToggleKind(kind)));
    let create = format!("新建{}", kind.label());
    widget(SidebarRow::new(kind.label()).tools_rest(RowToolsRest::Yield))
        .leading(chevron)
        .trailing(muted(move || count().to_string()))
        .tools(
            widget(sidebar_row_tool_button(Icons::Add, create))
                .on_cx(send::<_, Activate>(Msg::New(kind))),
        )
        .bind(move |row| {
            row.state = active(
                ui.area.get() == Area::Library
                    && ui.kind.get() == kind
                    && ui
                        .selection
                        .with(|selection| !matches!(selection, Some(Selection::Existing(_)))),
            );
        })
        .on_cx(send::<_, Activate>(Msg::ShowKind(kind)))
        .into_any()
}

fn object(ui: Ui, entity: EntityRef, title: String) -> AnyView {
    let current = entity.clone();
    widget(SidebarRow::new(title).depth(1))
        .bind(move |row| {
            row.state = active(
                ui.area.get() == Area::Library
                    && ui.selection.with(|selection| {
                        selection.as_ref().and_then(Selection::entity) == Some(&current)
                    }),
            );
        })
        .on_cx(send::<_, Activate>(Msg::Open(entity)))
        .into_any()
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
