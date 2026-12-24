//! 视图层：只读界面信号并发出消息，不直接访问业务数据。版式规则见仓库根目录的 DESIGN.md。

mod assistant;
mod audit;
mod chapters;
mod dialogs;
mod experience;
mod graph;
mod history;
mod library;
mod links;
pub mod mentions;
pub mod mini;
pub mod note;
mod object;
mod panel;
mod proposals;
mod relations;
mod search;
mod settings;
mod sidebar;
mod timeline;
mod titlebar;

use std::sync::Arc;

use ameya_core::services::{library::LibraryProjectSnapshot, timeline::Timeline};
use nana_ui::{
    core::{ControlSize, LineHeightSpec},
    css, icons_tabler as tabler,
    runtime::{
        rich::{RichSpanStyle, RichText},
        view::{
            action_menu_item, breadcrumb, button, capsule_bar, column, computed, dynamic, each,
            empty_state, entity_ref, group_block, heading_row, heading_tools, on_mount, row,
            select, settings_row, text_input, when, widget, AnyView, CapsuleItem, Computed,
            DesktopShellElExt, El, EntityRef, IntoProp, IntoView, NodeRef, SettingsRowElExt,
            Signal, StorePath, Writable,
        },
        ActionMenu, ActionMenuItem, Activate, Button, Card, DesktopShell, Dialog, FormField, Icon,
        IconButton, Icons, LengthSpec, ListItem, ModalInitialFocus, NodeStyle, RowToolsRest,
        ScrollAxes, ScrollView, SearchDropdown, SearchDropdownOption, SelectChanged, SelectOption,
        SemanticColorRole, SettingsRow, Stack, Text, TextArea, ViewContext, WorkspaceModel,
    },
    theme::{ElevationRole, RadiusTier, SpacingStep, TextWeight, TypeRole},
    widgets::{Breadcrumb, BreadcrumbEvent},
    ButtonKind, CardKind, RegionId, RegionRole, RegionState, WorkspaceLayout,
};

pub use titlebar::{path, path_title};

use crate::{
    message::Msg,
    ui::{entity_key, objects, send, Area, Kind, Shelf, Ui},
};

/// 右侧停靠面板的宽度：默认、最窄、最宽。
const PANEL: [f32; 3] = [360.0, 320.0, 640.0];
const SIDEBAR: [f32; 3] = [240.0, 200.0, 360.0];

#[derive(Clone, Copy)]
pub struct Refs {
    pub shell: EntityRef<DesktopShell>,
    pub breadcrumb: EntityRef<Breadcrumb>,
    pub status: EntityRef<Stack>,
}

impl Refs {
    pub fn new() -> Self {
        Self {
            shell: entity_ref(),
            breadcrumb: entity_ref(),
            status: entity_ref(),
        }
    }
}

pub fn shell(ui: Ui, refs: Refs) -> impl IntoView {
    let layout = WorkspaceLayout::new([
        RegionState::new(RegionId::Resources, RegionRole::Resources)
            .size(SIDEBAR[0])
            .min_size(SIDEBAR[1])
            .max_size(SIDEBAR[2])
            .collapsible(true)
            .resizable(true),
        RegionState::new(RegionId::Primary, RegionRole::Primary)
            .min_size(480.0)
            .fill_priority(1),
        RegionState::new(RegionId::Inspector, RegionRole::Inspector)
            .size(PANEL[0])
            .min_size(PANEL[1])
            .max_size(PANEL[2])
            .hidden(true)
            .resizable(true),
    ])
    .expect("工作区区域 id 唯一");
    let shell =
        widget(
            DesktopShell::from_model(WorkspaceModel::with_layout(layout))
                .title("Ameya")
                .title_center_width(480.0),
        )
        .entity_ref(refs.shell)
        .title_leading(
            widget(IconButton::new(Icons::Sidebar, "切换侧栏").with_tooltip("切换侧栏"))
                .on_cx(send::<_, Activate>(Msg::ToggleSidebar)),
        )
        .title_center(breadcrumb().entity_ref(refs.breadcrumb).on_cx(
            move |_, event: &BreadcrumbEvent, cx| {
                let step = path(ui).into_iter().nth(event.index);
                if let Some(message) = step.and_then(|step| step.target) {
                    cx.dispatch_program_all(message);
                }
            },
        ))
        .title_trailing(titlebar::tools(ui))
        .navigation(sidebar::sidebar(ui))
        .primary(page(ui))
        .inspector(panel::panel(ui));
    // 提示层在对话框之上，对话框打开时仍能看到保存失败等提示。
    widget(Stack::fill_column(0.0)).children((
        shell,
        dialogs::layer(ui),
        column().entity_ref(refs.status).css(css! {
            position: fixed; left: 0; top: 0; width: 100%; height: 100%;
        }),
    ))
}

fn page(ui: Ui) -> impl IntoView {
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
        Page::Settings => settings::page(ui).into_any(),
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
                "项目保存在本机。旧设定会按标题拆成条目，由你确认后才加入。",
            )))
            .icon(Icons::Workspace)
            .action(row().css(css! { gap: theme(space-sm); }).children((
                primary("导入已有设定", Msg::OpenImport),
                action("从空白开始", Msg::EditProject { create: true }),
                action("打开示例项目", Msg::CreateSample),
            ))),
    )
}

/// 打开对话框时先把焦点放到这里。
fn focus_first(dialog: &mut Dialog, node: NodeRef) {
    if let Some(id) = node.get() {
        *dialog = dialog.clone().initial_focus(ModalInitialFocus::Target(id));
    }
}

fn focus_on_mount(node: NodeRef) {
    on_mount(move |cx| {
        if let Some(id) = node.get_untracked() {
            if let Some(document) = cx.world().document_of(id) {
                let _ = cx.focus_node(document, id);
            }
        }
    });
}

/// 还没写名称时的占位。
pub fn untitled(shelf: &Shelf) -> String {
    format!("未命名{}", shelf.label())
}

// ---- 按钮与文字 ----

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

/// 行内的小按钮，和同一行的菜单等高。
fn row_action(label: impl IntoProp<String>, message: Msg) -> El<Button> {
    widget(Button::new("").size(ControlSize::Small))
        .label(label)
        .kind(ButtonKind::Subtle)
        .on_cx(send::<_, Activate>(message))
}

/// 标题行和列表行上的图标工具。
fn tool(icon: Icon, label: impl Into<Arc<str>>, message: Msg) -> El<IconButton> {
    let label = label.into();
    widget(IconButton::tool(icon, label.clone()).with_tooltip(label))
        .on_cx(send::<_, Activate>(message))
}

fn typed(value: impl IntoProp<String>, role: TypeRole, color: SemanticColorRole) -> El<Text> {
    widget(Text::new("").role(role).color(color)).value(value)
}

fn title(value: impl IntoProp<String>) -> El<Text> {
    widget(
        Text::new("")
            .role(TypeRole::Title)
            .weight(TextWeight::Semibold)
            .color(SemanticColorRole::Text)
            .truncating(),
    )
    .value(value)
}

/// 分组标题：小号、半粗、次要色。
fn caption(value: impl IntoProp<String>) -> El<Text> {
    widget(
        Text::new("")
            .role(TypeRole::Meta)
            .weight(TextWeight::Semibold)
            .color(SemanticColorRole::Muted),
    )
    .value(value)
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

/// 粗体的条目名称。
fn strong(value: impl IntoProp<String>) -> El<Text> {
    widget(
        Text::new("")
            .role(TypeRole::Heading)
            .weight(TextWeight::Semibold)
            .color(SemanticColorRole::Text),
    )
    .value(value)
}

// ---- 阅读 ----

const READING_LINE: f32 = 1.9;
const TITLE_LINE: f32 = 1.3;

/// 正文的字号和行高。
fn reading_style() -> NodeStyle {
    let mut style = NodeStyle::default();
    style.set_type_role(Some(TypeRole::Heading));
    style.set_foreground(Some(SemanticColorRole::Text));
    let layout = style.layout_mut();
    layout.width = Some(LengthSpec::Fill);
    layout.line_height = Some(LineHeightSpec::Relative(READING_LINE));
    style
}

/// 阅读用的窄栏，行长不超过 680。文字比栏缩进一级，悬停底色和输入边框落在缩进里。
fn reading_column(content: impl IntoView) -> El<ScrollView, impl IntoView> {
    scroll(
        column()
            .css(css! { width: 100%; align-items: center; padding: theme(space-page); })
            .children(
                column()
                    .css(css! { width: 100%; max-width: 680px; gap: theme(space-xxs); padding: theme(space-page) 0; })
                    .children(content),
            ),
    )
}

fn reading_title(name: impl IntoProp<String>, tools: impl IntoView) -> impl IntoView {
    heading_row(
        title(name),
        heading_tools(tools)
            .inline()
            .css(css! { gap: theme(space-sm); align-items: center; }),
    )
    .css(css! { width: 100%; padding: 0 theme(space-xxxl) theme(space-xl) theme(space-xxxl); })
}

/// 档案里的一节：小标题和正文同字号，靠字重区分。
fn reading_section(
    name: &'static str,
    tools: impl IntoView,
    content: impl IntoView,
) -> impl IntoView {
    column()
        .css(css! { width: 100%; padding: theme(space-page) 0 0 0; })
        .children((
            heading_row(strong(name), heading_tools(tools))
                .css(css! { width: 100%; padding: 0 theme(space-xxxl) theme(space-xs) theme(space-xxxl); }),
            content,
        ))
}

/// 一行一件事，整行可点。
fn line(
    name: String,
    content: RichText,
    tools: impl IntoView,
    message: Msg,
) -> El<ListItem, impl IntoView> {
    widget(
        ListItem::new("")
            .accessible_name(name)
            .auto_height(true)
            .tools_rest(RowToolsRest::Reserve),
    )
    .css(css! { padding: theme(space-xxs) theme(space-xxxl); border-radius: theme(radius-md); })
    .tools(row().css(css! { gap: theme(space-xxs); }).children(tools))
    .on_cx(send::<_, Activate>(message))
    .children(widget(
        Text::new("").content(content).style(reading_style()),
    ))
}

/// 文字里提到的名称加下划线。
fn linked(text: &str, name: &str) -> RichText {
    let mut rich = RichText::new(text);
    if let Some(at) = text.find(name).filter(|_| !name.is_empty()) {
        rich.set_span(at..at + name.len(), RichSpanStyle::new().underline());
    }
    rich
}

// ---- 版式 ----

/// 滚动的居中内容列，所有以阅读和填写为主的页面共用。
fn page_column(content: impl IntoView) -> El<ScrollView, impl IntoView> {
    scroll(
        column()
            .css(css! { width: 100%; align-items: center; padding: theme(space-page); })
            .children(
                column()
                    .css(css! { width: 100%; max-width: 760px; gap: theme(space-page-tight); })
                    .children(content),
            ),
    )
}

/// 页面标题行：左侧标题，右侧筛选和新建。
fn page_title(name: impl IntoProp<String>, tools: impl IntoView) -> impl IntoView {
    heading_row(
        title(name),
        heading_tools(tools)
            .inline()
            .css(css! { gap: theme(space-sm); }),
    )
}

/// 一组相关的行：小标题在上，淡底块在下。
fn group(name: impl IntoProp<String>, tools: impl IntoView, rows: impl IntoView) -> impl IntoView {
    captioned(name, tools, group_block(rows))
}

/// 小标题加内容。可点开的列表直接平铺，不套底色。
fn captioned(
    name: impl IntoProp<String>,
    tools: impl IntoView,
    content: impl IntoView,
) -> El<Stack, impl IntoView> {
    column()
        .css(css! { gap: theme(space-sm); width: 100%; })
        .children((
            heading_row(caption(name), heading_tools(tools))
                .css(css! { padding: 0 theme(space-xl); width: 100%; }),
            content,
        ))
}

/// 分组里的一行：名称在左，控件右对齐成一列。
fn property(label: &'static str, control: impl IntoView) -> El<SettingsRow, impl IntoView> {
    settings_row(label).control(
        column()
            .css(css! { width: 320px; flex-shrink: 0; align-items: stretch; })
            .children(control),
    )
}

fn text_property(
    label: &'static str,
    placeholder: &'static str,
    value: impl Writable<String>,
) -> impl IntoView {
    property(label, line_input(label, placeholder, value))
}

/// 只读的一行：名称在左，取值在右。
fn fact(label: &'static str, value: String) -> impl IntoView {
    settings_row(label).control(muted(value))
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

/// 页面上的一段长文字：小标题和其他分组对齐，输入框占满内容列。
fn passage(
    label: &'static str,
    placeholder: &'static str,
    rows: usize,
    value: impl Writable<String>,
) -> impl IntoView {
    captioned(label, (), long_input(label, placeholder, rows, value))
}

/// 平铺的可点列表行，文字与小标题左缘对齐。
fn list_row(label: impl IntoProp<String>) -> El<ListItem> {
    widget(ListItem::new("").tools_rest(RowToolsRest::Reserve))
        .css(css! { padding: 0 theme(space-xl); })
        .label(label)
}

/// 浮在内容上的卡片：输入区、保存栏。
fn raised(content: impl IntoView) -> El<Card, impl IntoView> {
    let mut card = Card::new().kind(CardKind::Surface);
    card.style = card
        .style
        .clone()
        .surface(SemanticColorRole::Raised)
        .border(SemanticColorRole::BorderSoft, nana_ui::HAIRLINE)
        .radius(RadiusTier::Xxl)
        .gap_step(SpacingStep::Xs)
        .padding_step(SpacingStep::Md, SpacingStep::Md)
        .elevation(ElevationRole::Surface);
    widget(card)
        .css(css! { width: 100%; max-width: 760px; flex-shrink: 0; })
        .children(content)
}

/// 固定在内容列底部的一条，两侧与内容列对齐。
fn dock(content: impl IntoView) -> impl IntoView {
    column()
        .css(css! { width: 100%; flex-shrink: 0; align-items: center; padding: theme(space-md) theme(space-page) theme(space-xxxl) theme(space-page); })
        .children(content)
}

/// 就地展开的小表单，与它所属的列表同宽。
fn form_block(ui: Ui, content: impl IntoView) -> impl IntoView {
    ui.reveal(ui.object_page, ui.open_form);
    widget(
        Stack::column(0.0)
            .width(LengthSpec::Fill)
            .surface(SemanticColorRole::Subtle)
            .radius(RadiusTier::Md)
            .gap_step(SpacingStep::Xl)
            .padding_step(SpacingStep::Xxxl, SpacingStep::Xxxl),
    )
    .node_ref(ui.open_form)
    .children(content)
}

/// 一排操作，靠右，主按钮在最后。
fn buttons() -> El<Stack> {
    row().css(
        css! { gap: theme(space-sm); width: 100%; justify-content: flex-end; align-items: center; },
    )
}

fn scroll(content: impl IntoView) -> El<ScrollView, impl IntoView> {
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

// ---- 输入 ----

/// 名称在上、控件在下的表单项，用于面板和对话框这类窄处。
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
    rows: usize,
    value: impl Writable<String>,
) -> El<FormField> {
    field(label, long_input(label, placeholder, rows, value))
}

/// 随内容增高的多行输入，至少 `rows` 行。
fn long_input(
    label: &'static str,
    placeholder: &'static str,
    rows: usize,
    value: impl Writable<String>,
) -> El<TextArea> {
    widget(TextArea::new("").auto_grow(rows, rows.max(12)))
        .label(Some(Arc::from(label)))
        .placeholder(Arc::from(placeholder))
        .model(value)
        .width(Some(LengthSpec::Fill))
}

/// 排进先后的事件，从早到晚。
fn event_options(ui: Ui, none: &'static str) -> Vec<SelectOption> {
    ui.library.with(|library| {
        std::iter::once(SelectOption::new("", none))
            .chain(
                Timeline::new(library)
                    .events()
                    .iter()
                    .map(|event| SelectOption::new(event.id.clone(), event.title.clone())),
            )
            .collect()
    })
}

/// 选一个事件，或者不限。
fn event_choice(
    ui: Ui,
    label: &'static str,
    none: &'static str,
    value: impl StorePath<Value = Option<String>>,
) -> impl IntoView {
    select()
        .label(Some(Arc::from(label)))
        .width(Some(LengthSpec::Fill))
        .options(move || event_options(ui, none))
        .value(move || Some(Arc::from(value.get().unwrap_or_default())))
        .on(move |event: &SelectChanged| {
            value.set(Some(event.value.to_string()).filter(|id| !id.is_empty()));
        })
}

fn event_field(
    ui: Ui,
    label: &'static str,
    none: &'static str,
    value: impl StorePath<Value = Option<String>>,
) -> impl IntoView {
    field(label, event_choice(ui, label, none, value))
}

/// 选择看哪个事件之后的样子；没有排好先后的事件时不出现。
fn as_of(ui: Ui) -> impl IntoView {
    when(
        move || event_options(ui, "").len() > 1,
        move || {
            picker(
                "截至",
                tabler::CLOCK,
                move || event_options(ui, "现在"),
                ui.moment,
            )
        },
    )
}

/// 胶囊形的取值菜单，放在输入区和标题行里。
fn picker(
    name: &'static str,
    icon: Icon,
    options: impl Fn() -> Vec<SelectOption> + Send + 'static,
    value: Signal<Option<Arc<str>>>,
) -> impl IntoView {
    choice_menu(
        name,
        icon,
        options,
        move || value.get(),
        move |chosen, _| value.set(Some(chosen)),
    )
}

/// 外观和 [`picker`] 相同，选中后发出消息。
fn value_menu(
    name: &'static str,
    icon: Icon,
    options: impl Fn() -> Vec<SelectOption> + Send + 'static,
    value: impl Fn() -> Option<Arc<str>> + Send + 'static,
    message: impl Fn(Arc<str>) -> Msg + Clone + Send + 'static,
) -> impl IntoView {
    choice_menu(name, icon, options, value, move |chosen, cx| {
        cx.dispatch_program_all(message(chosen));
    })
}

fn choice_menu(
    name: &'static str,
    icon: Icon,
    options: impl Fn() -> Vec<SelectOption> + Send + 'static,
    value: impl Fn() -> Option<Arc<str>> + Send + 'static,
    choose: impl Fn(Arc<str>, &mut ViewContext<'_, ActionMenuItem>) + Clone + Send + 'static,
) -> impl IntoView {
    let options = computed(options);
    let value = computed(value);
    let label = computed(move || {
        let value = value.get();
        options.with(|options| {
            options
                .iter()
                .find(|option| Some(&option.value) == value.as_ref())
                .map_or_else(|| Arc::from(name), |option| option.label.clone())
        })
    });
    widget(
        ActionMenu::new()
            .picker_trigger(Some(icon), name)
            .trigger_kind(ButtonKind::Ghost)
            .accessible_name(name),
    )
    .label(move || label.get())
    .children(each(
        options,
        |option| (option.value.clone(), option.label.clone()),
        move |option| {
            let (current, chosen) = (option.value.clone(), option.value);
            let choose = choose.clone();
            action_menu_item(option.label)
                .active(move || value.with(|value| value.as_ref() == Some(&current)))
                .on_cx(move |_, _: &Activate, cx| choose(chosen.clone(), cx))
        },
    ))
}

/// 按名称搜索的对象选择器，选项随资料库更新。
fn object_picker(
    ui: Ui,
    placeholder: &'static str,
    accepts: impl Fn(Kind, &str) -> bool + Send + 'static,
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
    accepts: impl Fn(Kind, &str) -> bool + Send + 'static,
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
