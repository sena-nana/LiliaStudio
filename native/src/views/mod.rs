//! 视图层：只读界面信号并发出消息，不直接访问业务数据。

mod assistant;
mod audit;
mod dialogs;
mod graph;
mod library;
mod settings;
mod sidebar;
mod timeline;

use std::sync::Arc;

use ameya_core::services::library::LibraryProjectSnapshot;
use nana_ui::{
    css,
    runtime::{
        view::{
            button, capsule_bar, column, computed, divider, dynamic, empty_state, entity_ref,
            heading_row, heading_tools, row, select, text_area, text_input, widget, AnyView,
            CapsuleItem, Computed, DesktopShellElExt, El, EntityRef, IntoProp, IntoView, Signal,
            Writable,
        },
        Activate, Button, Card, CommandPalette, CommandPaletteEvent, CommandPaletteItem,
        DesktopShell, Divider, FormField, Icon, IconButton, Icons, LengthSpec, NodeStyle,
        OverlayHost, ScrollAxes, ScrollView, SearchDropdown, SearchDropdownOption, Select,
        SelectOption, SemanticColorRole, Stack, Text, WorkspaceModel,
    },
    theme::{RadiusTier, TypeRole},
    ButtonKind, RegionId, RegionRole, RegionState, WorkspaceLayout,
};

use crate::{
    app::Context,
    message::Msg,
    ui::{entity_key, objects, send, Area, Kind, Ui},
};

#[derive(Clone, Copy)]
pub struct Refs {
    pub shell: EntityRef<DesktopShell>,
    pub overlay: EntityRef<OverlayHost>,
    pub status: EntityRef<Stack>,
}

impl Refs {
    pub fn new() -> Self {
        Self {
            shell: entity_ref(),
            overlay: entity_ref(),
            status: entity_ref(),
        }
    }
}

pub fn shell(ui: Ui, refs: Refs, context: Context) -> impl IntoView {
    let layout = WorkspaceLayout::new([
        RegionState::new(RegionId::Resources, RegionRole::Resources)
            .size(220.0)
            .min_size(180.0)
            .max_size(360.0)
            .collapsible(true)
            .resizable(true),
        RegionState::new(RegionId::Primary, RegionRole::Primary)
            .min_size(480.0)
            .fill_priority(1),
    ])
    .expect("工作区区域 id 唯一");
    let shell =
        widget(DesktopShell::from_model(WorkspaceModel::with_layout(layout)).title("Ameya"))
            .entity_ref(refs.shell)
            .title_leading(
                widget(IconButton::new(Icons::Sidebar, "切换侧栏"))
                    .on_cx(send::<_, Activate>(Msg::ToggleSidebar)),
            )
            .navigation(sidebar::sidebar(ui))
            .primary(page(ui, context));
    // 提示层在对话框之上，对话框打开时仍能看到保存失败等提示。
    widget(Stack::fill_column(0.0)).children((
        shell,
        dialogs::layer(ui, refs.overlay),
        column().entity_ref(refs.status).css(css! {
            position: fixed; left: 0; top: 0; width: 100%; height: 100%;
        }),
    ))
}

fn page(ui: Ui, context: Context) -> impl IntoView {
    #[derive(Clone, PartialEq)]
    enum Page {
        Fatal(String),
        Settings,
        Empty,
        Main(Area),
    }
    let current = computed(move || {
        if let Some(error) = ui.fatal.get() {
            return Page::Fatal(error);
        }
        match ui.area.get() {
            Area::Settings => Page::Settings,
            _ if ui.project_id.with(Option::is_none) => Page::Empty,
            area => Page::Main(area),
        }
    });
    widget(Stack::fill_column(0.0)).children(dynamic(current, move |page| match page {
        Page::Fatal(error) => centered(
            empty_state("无法打开本地数据")
                .message(Some(Arc::from(error.as_str())))
                .icon(Icons::AlertTriangle),
        ),
        Page::Settings => settings::page(ui, context.clone()).into_any(),
        Page::Empty => welcome(),
        Page::Main(Area::Graph) => graph::page(ui).into_any(),
        Page::Main(Area::Timeline) => timeline::page(ui).into_any(),
        Page::Main(Area::Audit) => audit::page(ui).into_any(),
        Page::Main(Area::Assistant) => assistant::page(ui).into_any(),
        Page::Main(_) => library::page(ui).into_any(),
    }))
}

fn welcome() -> AnyView {
    centered(
        empty_state("从一个项目开始")
            .message(Some(Arc::from(
                "项目保存在本机。可以新建空项目，或先用示例项目了解资料、图谱和审计如何配合。",
            )))
            .icon(Icons::Workspace)
            .action(row().gap(8).children((
                primary("新建项目", Msg::EditProject { create: true }),
                action("打开示例项目", Msg::CreateSample),
                action("导入归档", Msg::Import),
            ))),
    )
}

pub fn command_palette(items: Vec<CommandPaletteItem>) -> impl IntoView {
    widget(
        CommandPalette::new("搜索与命令", items)
            .filtered_items(true)
            .placeholder("搜索对象或命令")
            .empty_label("没有匹配的对象或命令"),
    )
    .on_cx(|_, event: &CommandPaletteEvent, cx| {
        cx.dispatch_program_all(Msg::Palette(event.clone()));
    })
}

// ---- 共用的小部件 ----

fn action(label: impl IntoProp<String>, message: Msg) -> El<Button> {
    button(label)
        .kind(ButtonKind::Subtle)
        .on_cx(send::<_, Activate>(message))
}

fn primary(label: impl IntoProp<String>, message: Msg) -> El<Button> {
    action(label, message).kind(ButtonKind::Primary)
}

fn quiet(label: impl IntoProp<String>, message: Msg) -> El<Button> {
    action(label, message).kind(ButtonKind::Ghost)
}

fn typed(value: impl IntoProp<String>, role: TypeRole, color: SemanticColorRole) -> El<Text> {
    widget(Text::new("").role(role).color(color)).value(value)
}

fn heading(value: impl IntoProp<String>) -> El<Text> {
    typed(value, TypeRole::Heading, SemanticColorRole::Text)
}

fn section(value: impl IntoProp<String>) -> El<Text> {
    typed(value, TypeRole::Section, SemanticColorRole::Text)
}

fn muted(value: impl IntoProp<String>) -> El<Text> {
    typed(value, TypeRole::Meta, SemanticColorRole::Muted)
}

fn body(value: impl IntoProp<String>) -> El<Text> {
    typed(value, TypeRole::Body, SemanticColorRole::Text)
}

/// 页面顶栏：左侧标题，右侧操作。
fn page_header(title: impl IntoProp<String>, tools: impl IntoView) -> impl IntoView {
    column()
        .css(css! { width: 100%; flex-shrink: 0; })
        .children((
            heading_row(
                heading(title),
                heading_tools(tools)
                    .inline()
                    .css(css! { gap: theme(space-md); }),
            )
            .css(css! { padding: 0 theme(space-xxxl); height: 48px; width: 100%; }),
            divider(),
        ))
}

fn tab<K>(key: K, icon: Icon, label: &'static str) -> CapsuleItem<K> {
    CapsuleItem::new(key, icon, label)
}

/// 切换同一页面内的视图；表单里的取值用分段控件。
fn switcher<K: Copy + PartialEq + Send + 'static>(
    label: &'static str,
    tabs: impl IntoIterator<Item = CapsuleItem<K>>,
    current: Signal<K>,
    mut select: impl FnMut(K) + Send + 'static,
) -> impl IntoView {
    capsule_bar(tabs, move || Some(current.get()))
        .label(label)
        .expand_active_label(false)
        .on_select(move |key| {
            if let Some(key) = key {
                select(key);
            }
        })
}

/// 主区内的左右分栏：左侧固定宽度，右侧占满。
fn split(side: impl IntoView, main: impl IntoView) -> impl IntoView {
    row()
        .css(css! { width: 100%; height: 100%; flex-grow: 1; min-height: 0; })
        .children((
            side,
            widget(Divider::vertical()),
            column()
                .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; height: 100%; })
                .children(main),
        ))
}

fn card(content: impl IntoView) -> El<Card, impl IntoView> {
    widget(
        Card::new()
            .border(SemanticColorRole::BorderSoft)
            .radius(RadiusTier::Lg),
    )
    .css(css! { width: 100%; })
    .children(content)
}

fn scroll(content: impl IntoView) -> impl IntoView {
    widget(ScrollView::new(ScrollAxes::Vertical))
        .css(css! { flex-grow: 1; min-height: 0; width: 100%; })
        .children(content)
}

fn filled() -> NodeStyle {
    let mut style = NodeStyle::default();
    let layout = Arc::make_mut(&mut style.layout);
    layout.width = Some(LengthSpec::Fill);
    layout.height = Some(LengthSpec::Fill);
    style
}

fn centered(content: impl IntoView) -> AnyView {
    column()
        .css(css! {
            align-items: center; justify-content: center;
            width: 100%; height: 100%; flex-grow: 1; padding: theme(space-page);
        })
        .children(column().css(css! { max-width: 480px; }).children(content))
        .into_any()
}

fn field(label: &'static str, control: impl IntoView) -> El<FormField> {
    widget(FormField::new(label))
        .css(css! { width: 100%; min-width: 0; })
        .control(control)
}

fn line_field(
    label: &'static str,
    placeholder: &'static str,
    value: impl Writable<String>,
) -> El<FormField> {
    field(label, line_input(label, placeholder, value))
}

fn line_input(
    label: &'static str,
    placeholder: &'static str,
    value: impl Writable<String>,
) -> impl IntoView {
    text_input()
        .label(Some(Arc::from(label)))
        .placeholder(Arc::from(placeholder))
        .model(value)
        .width(Some(LengthSpec::Fill))
}

fn area_field(
    label: &'static str,
    placeholder: &'static str,
    height: f32,
    value: impl Writable<String>,
) -> El<FormField> {
    field(
        label,
        text_area()
            .label(Some(Arc::from(label)))
            .placeholder(Arc::from(placeholder))
            .model(value)
            .width(Some(LengthSpec::Fill))
            .height(Some(LengthSpec::Px(height)))
            .css(css! { border-radius: theme(radius-lg); }),
    )
}

fn pair(left: impl IntoView, right: impl IntoView) -> impl IntoView {
    let half = || column().css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; });
    row()
        .css(css! { gap: theme(space-xl); width: 100%; align-items: flex-start; })
        .children((half().children(left), half().children(right)))
}

fn choice(
    label: &'static str,
    options: impl IntoProp<Vec<SelectOption>>,
    value: impl Writable<Option<Arc<str>>>,
) -> El<Select> {
    select()
        .label(Some(Arc::from(label)))
        .options(options)
        .model(value)
        .width(Some(LengthSpec::Px(180.0)))
}

/// 按名称搜索的对象选择器，选项随资料库更新。
fn object_picker(
    ui: Ui,
    placeholder: &'static str,
    accepts: impl Fn(Kind, &str) -> bool + Send + Copy + 'static,
    selected: impl Fn() -> Option<Arc<str>> + Send + 'static,
) -> El<SearchDropdown> {
    let options = object_options(ui, accepts);
    widget(SearchDropdown::new(None::<Arc<str>>).placeholder(placeholder)).bind(move |view| {
        view.options = options.get();
        view.value = selected();
    })
}

fn object_options(
    ui: Ui,
    accepts: impl Fn(Kind, &str) -> bool + Send + Copy + 'static,
) -> Computed<Vec<SearchDropdownOption>> {
    computed(move || {
        ui.library.with(|library: &LibraryProjectSnapshot| {
            objects(library)
                .into_iter()
                .filter(|row| accepts(row.kind, &entity_key(&row.entity)))
                .map(|row| {
                    SearchDropdownOption::new(entity_key(&row.entity), row.title)
                        .hint(row.kind.label())
                })
                .collect::<Vec<_>>()
        })
    })
}

fn is<T: PartialEq + Copy + Send + 'static>(
    current: Signal<T>,
    value: T,
) -> impl Fn() -> bool + Send + 'static {
    move || current.get() == value
}

fn time(stamp: &str) -> String {
    stamp.get(..16).unwrap_or(stamp).replace('T', " ")
}
