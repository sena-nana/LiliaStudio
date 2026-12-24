//! 正文段落和 `@` 引用：输入 `@` 后在段落下方列出对象，
//! 选中的对象由 `app.rs` 插入，这里只维护正在输入的引用。

use std::collections::HashSet;

use ameya_core::domain::relation::EntityRef;
use nana_ui::runtime::ComponentView as _;
use nana_ui::{
    code_editor::{RichTextEditor, RichTextEditorEvent},
    css,
    platform::KeyInput,
    runtime::{
        rich::{RichText, OBJECT_REPLACEMENT},
        view::{
            column, computed, each, node_ref, on_mount, row, signal, theme_signal, untrack, when,
            widget, AnyView, Computed, El, IntoView, NodeRef, StorePath,
        },
        Activate, AppContext, Entity, LengthSpec, SemanticColorRole, StableNodeId, Stack, Text,
    },
    theme::{ElevationRole, RadiusTier},
    CompiledTheme, HAIRLINE,
};

use super::{experience, list_row, muted, object::writing, relations, row_action, Msg};
use crate::{
    name_links::{FoundName, Names},
    rich_convert::{
        end_headings_at_line_breaks, mentioned, tint_mentions, untint_mentions, MentionColors,
    },
    ui::{entity_key, matching, send, title_of, EditorKey, Kind, Ui},
};

/// 提示里最多写出几个名称。
const HINTED_NAMES: usize = 3;
const MENU_ROWS: usize = 5;
pub const MENU_WIDTH: f32 = 280.0;
const QUERY_CHARS: usize = 20;

/// 光标前正在输入的 `@名称`，`start` 是 `@` 的字节位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    pub start: usize,
    pub end: usize,
    /// 原样保留大小写，新建对象时用作名称。
    pub typed: String,
    pub query: String,
    pub selected: usize,
    pub dismissed: bool,
    /// 正在写的对象，不能引用自己。
    pub own: Option<EntityRef>,
}

impl Mention {
    fn at(text: &str, selection: (usize, usize)) -> Option<Self> {
        let (anchor, end) = selection;
        let before = text.get(..end).filter(|_| anchor == end)?;
        let start = before.rfind('@')?;
        let query = &before[start + 1..];
        let broken = query.chars().count() > QUERY_CHARS
            || query.contains(|c: char| c.is_whitespace() || c == OBJECT_REPLACEMENT);
        // 邮箱地址里的 @ 不是引用。
        let inside_word = before[..start].ends_with(|c: char| c.is_ascii_alphanumeric());
        (!broken && !inside_word).then(|| Self {
            start,
            end,
            typed: query.into(),
            query: query.to_lowercase(),
            selected: 0,
            dismissed: false,
            own: None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Candidate {
    Object(EntityRef, String),
    New(String),
}

pub fn candidates(ui: Ui) -> Vec<Candidate> {
    let Some(mention) = ui.mention.get().filter(|mention| !mention.dismissed) else {
        return Vec::new();
    };
    let found = matching(ui, &mention.query, mention.own.as_ref());
    // 没有同名对象时，最后一行用这段文字新建。
    let fresh = !mention.typed.is_empty() && found.iter().all(|row| row.title != mention.typed);
    let mut rows: Vec<_> = found
        .into_iter()
        .take(MENU_ROWS)
        .map(|row| Candidate::Object(row.entity, row.title))
        .collect();
    if fresh {
        rows.push(Candidate::New(mention.typed));
    }
    rows
}

/// 正文里可以改为引用的名称，不含当前对象和规则。
pub fn linkable(ui: Ui) -> Names {
    let current = ui.current();
    ui.library.with(|library| {
        let entries = library.entries.iter();
        let characters = library.characters.iter();
        let events = library.events.iter();
        Names::new(
            entries
                .map(|item| (&item.title, Kind::Entry.entity(&item.id)))
                .chain(characters.map(|item| (&item.name, Kind::Character.entity(&item.id))))
                .chain(events.map(|item| (&item.title, Kind::Event.entity(&item.id))))
                .map(|(title, entity)| (title.clone(), entity)),
            current.as_ref(),
        )
    })
}

/// 菜单是否展开着。
pub fn choosing(ui: Ui) -> bool {
    ui.mention_place.get_untracked().is_some() && !untrack(|| candidates(ui)).is_empty()
}

pub fn dismiss(ui: Ui) {
    ui.mention.update(|mention| {
        if let Some(mention) = mention {
            mention.dismissed = true;
        }
    });
}

/// 键盘选中的对象，选中的是“新建”时为空。
pub fn chosen(ui: Ui) -> Option<EntityRef> {
    let selected = ui
        .mention
        .with_untracked(|mention| mention.as_ref().map_or(0, |item| item.selected));
    match candidates(ui).into_iter().nth(selected)? {
        Candidate::Object(entity, _) => Some(entity),
        Candidate::New(_) => None,
    }
}

pub fn colors(theme: &CompiledTheme) -> MentionColors {
    let palette = theme.palette();
    MentionColors {
        text: palette.text.as_rgba_array(),
        underline: palette.text.as_rgba_array(),
    }
}

/// 记下输入框的位置；刚添加的段落出现后直接开始写。
pub fn register(ui: Ui, field: &'static str, id: StableNodeId, cx: &mut AppContext) {
    ui.fields.update(|fields| {
        fields.retain(|(name, _)| *name != field);
        fields.push((field, id));
    });
    if ui.focus_next.get_untracked() == Some(field) {
        ui.focus_next.set(None);
        if let Some(document) = cx.world().document_of(id) {
            let _ = cx.focus_node(document, id);
        }
    }
}

/// 正文的一段。平时只有文字，点进来才出现边框和字段名。
pub fn passage(ui: Ui, name: &'static str, content: impl StorePath<Value = RichText>) -> AnyView {
    let node = node_ref();
    let frame = node_ref();
    let here = computed(move || {
        ui.writing.with(|writing| {
            writing
                .as_ref()
                .is_some_and(|writing| writing.field == name)
        })
    });
    on_mount(move |cx| {
        if let Some(id) = node.get_untracked() {
            register(ui, name, id, cx);
        }
    });
    let prose = Prose {
        name,
        node,
        frame,
        page: ui.object_page,
        here,
    };
    let names = computed(move || {
        if here.get() {
            linkable(ui)
        } else {
            Names::default()
        }
    });
    let found = computed(move || names.with(|names| content.with(|content| names.find(content))));
    let empty = move || !here.get() && content.with(RichText::is_empty);
    let own = move || ui.current();
    writing(
        ui,
        name,
        widget(
            Stack::column(0.0)
                .width(LengthSpec::Fill)
                .radius(RadiusTier::Md),
        )
        .css(css! { position: relative; padding: theme(space-md) theme(space-xxxl); })
        .node_ref(frame)
        .bind(move |stack| {
            let color = if here.get() {
                SemanticColorRole::BorderStrong
            } else {
                SemanticColorRole::Background
            };
            *stack = stack.clone().border(color, HAIRLINE);
        })
        .children((
            prose.editor(ui, content, own, |_| false),
            when(empty, move || placeholder(name)),
            when(move || here.get(), move || legend(name)),
            when(
                move || !found.with(Vec::is_empty),
                move || name_hint(name, found),
            ),
            prose.menu(ui),
        )),
    )
    .into_any()
}

/// 从外面换掉编辑器里的文字，光标留在新文字的范围内。
pub fn replace_text(view: &mut RichTextEditor, value: RichText) {
    let mut next = view.clone();
    next.value = value;
    view.reconcile(next);
}

/// 能输入 `@` 的一段文字。
#[derive(Clone, Copy)]
pub struct Prose {
    pub name: &'static str,
    pub node: NodeRef,
    /// 菜单相对它定位。
    pub frame: NodeRef,
    /// 所在的滚动区。
    pub page: NodeRef,
    /// 焦点是否在这一段里。
    pub here: Computed<bool>,
}

impl Prose {
    /// 菜单没有用到的按键交给 `keys`，返回真就不再输入。
    pub fn editor(
        self,
        ui: Ui,
        content: impl StorePath<Value = RichText>,
        own: impl Fn() -> Option<EntityRef> + Send + 'static,
        keys: impl Fn(&KeyInput) -> bool + Send + 'static,
    ) -> El<RichTextEditor> {
        let Self {
            name,
            node,
            frame,
            here,
            ..
        } = self;
        let theme = theme_signal();
        on_mount(move |cx| {
            if let Some(id) = node.get_untracked() {
                let entity = Entity::<RichTextEditor>::from_stable_id(id);
                let _ = cx.on_key(entity, move |key| {
                    here.get() && key.is_pressed() && (menu_key(ui, key) || keys(key))
                });
            }
        });
        widget(
            RichTextEditor::new("")
                .accessible_name(name)
                .style(super::reading_style()),
        )
        .node_ref(node)
        .bind(move |view| {
            let colors = theme.with(|theme| colors(theme));
            let value = tint_mentions(&content.get(), colors);
            if view.value != value {
                replace_text(view, value);
            }
        })
        .on_cx(move |view, event: &RichTextEditorEvent, cx| {
            match event {
                RichTextEditorEvent::Changed(_) => {
                    end_headings_at_line_breaks(&mut view.value);
                    content.set(untint_mentions(&view.value));
                }
                RichTextEditorEvent::ObjectActivated { id, .. }
                    if !here.get() || ui.entering.get() =>
                {
                    if let Some(target) = mentioned(*id) {
                        cx.dispatch_program_all(Msg::Open(target));
                    }
                }
                _ => {}
            }
            ui.mention_editor.set(node.get_untracked());
            ui.mention_frame.set(frame.get_untracked());
            let mention = Mention::at(view.value.text(), view.selection());
            track(
                ui,
                mention.map(|mention| Mention {
                    own: own(),
                    ..mention
                }),
            );
        })
    }

    pub fn menu(self, ui: Ui) -> impl IntoView {
        let Self { here, page, .. } = self;
        let options = computed(move || {
            if here.get() {
                candidates(ui)
            } else {
                Vec::new()
            }
        });
        when(
            move || !options.with(Vec::is_empty) && ui.mention_place.with(Option::is_some),
            move || menu(ui, page, options),
        )
    }
}

/// 空段落在原位写明是哪一段。
fn placeholder(name: &'static str) -> impl IntoView {
    row()
        .css(css! { position: absolute; left: 0; right: 0; top: 0; padding: theme(space-md) theme(space-xxxl); pointer-events: none; })
        .children(faint(name))
}

pub fn faint(name: &'static str) -> impl IntoView {
    let mut style = super::reading_style();
    style.set_foreground(Some(SemanticColorRole::Faint));
    widget(Text::new(name).style(style))
}

/// 压在上边框右侧的字段名，不占正文的位置。
fn legend(name: &'static str) -> impl IntoView {
    row()
        .css(css! { position: absolute; left: 0; right: 0; top: -11px; padding: 0 theme(space-xxxl); justify-content: flex-end; pointer-events: none; })
        .children(
            widget(Stack::row(0.0).surface(SemanticColorRole::Background))
                .css(css! { padding: 0 theme(space-sm); })
                .children(muted(name)),
        )
}

/// 压在下边框上的提示：这一段里有几个名称还不是引用。
fn name_hint(field: &'static str, found: Computed<Vec<FoundName>>) -> impl IntoView {
    let label = move || {
        found.with(|found| {
            let mut titles: Vec<_> = Vec::new();
            for name in found {
                if !titles.contains(&name.title.as_str()) {
                    titles.push(&name.title);
                }
            }
            let more = if titles.len() > HINTED_NAMES {
                "等"
            } else {
                ""
            };
            let shown = titles[..titles.len().min(HINTED_NAMES)].join("、");
            format!("发现 {} 个可引用的名称：{shown}{more}", found.len())
        })
    };
    row()
        .css(css! { position: absolute; left: 0; right: 0; bottom: -14px; z-index: 10; padding: 0 theme(space-xxxl); justify-content: flex-end; pointer-events: none; })
        .children(
            widget(Stack::row(0.0).surface(SemanticColorRole::Background))
                .css(css! { padding: 0 theme(space-sm); gap: theme(space-sm); align-items: center; pointer-events: auto; })
                .children((muted(label), row_action("转为引用", Msg::LinkNames(field)))),
        )
}

fn menu(ui: Ui, page: NodeRef, options: Computed<Vec<Candidate>>) -> impl IntoView {
    ui.reveal(page, ui.mention_menu);
    let selected = move || {
        ui.mention
            .with(|item| item.as_ref().map_or(0, |m| m.selected))
    };
    let (left, top) = ui.mention_place.get_untracked().unwrap_or_default();
    let card = Stack::column(0.0)
        .width(LengthSpec::Px(MENU_WIDTH))
        .surface(SemanticColorRole::Raised)
        .border(SemanticColorRole::BorderSoft, HAIRLINE)
        .radius(RadiusTier::Lg)
        .elevation(ElevationRole::Surface)
        .with_layout(|layout| {
            layout.offset_left = Some(LengthSpec::Px(left));
            layout.offset_top = Some(LengthSpec::Px(top));
        });
    widget(card)
    .css(css! { position: absolute; z-index: 20; padding: theme(space-xs); gap: theme(space-xxs); })
    .node_ref(ui.mention_menu)
    .children(each(
        computed(move || options.get().into_iter().enumerate().collect::<Vec<_>>()),
        Clone::clone,
        move |(index, candidate)| {
            let (label, message) = match candidate {
                Candidate::Object(entity, title) => (title, Msg::InsertMention(entity)),
                Candidate::New(title) => (format!("新建「{title}」"), Msg::CreateMention),
            };
            list_row(label)
                .css(css! { border-radius: theme(radius-md); })
                .selected(move || selected() == index)
                .on_cx(send::<_, Activate>(message))
        },
    ))
}

/// 同一个 `@` 继续输入时保留关闭状态；内容没变就保留选中的行。
fn track(ui: Ui, next: Option<Mention>) {
    let previous = ui.mention.get_untracked();
    let next = next.map(|mut next| {
        if let Some(previous) = previous.as_ref().filter(|item| item.start == next.start) {
            next.dismissed = previous.dismissed;
            if previous.query == next.query {
                next.selected = previous.selected;
            }
        }
        next
    });
    let moved = previous.as_ref().map(|item| item.start) != next.as_ref().map(|item| item.start);
    if moved {
        ui.mention_place.set(None);
    }
    if next != previous {
        ui.mention.set(next);
    }
}

fn menu_key(ui: Ui, key: &KeyInput) -> bool {
    let options = candidates(ui);
    let count = options.len();
    if count == 0 {
        return false;
    }
    let change = |apply: &dyn Fn(&mut Mention)| {
        ui.mention.update(|mention| {
            if let Some(mention) = mention {
                apply(mention);
            }
        });
    };
    let creates = key.modifiers.control || key.modifiers.meta;
    match key.logical.0.as_ref() {
        "ArrowDown" => change(&|item| item.selected = (item.selected + 1) % count),
        "ArrowUp" => change(&|item| item.selected = (item.selected + count - 1) % count),
        "Enter" if creates => {
            if matches!(options.last(), Some(Candidate::New(_))) {
                ui.editor_key.set(Some(EditorKey::CreateMention));
            }
        }
        "Enter" | "Tab" => ui.editor_key.set(Some(EditorKey::Mention)),
        "Escape" => change(&|item| item.dismissed = true),
        _ => return false,
    }
    true
}

/// 提到当前对象的其他对象，已经写在关系和经历里的不再列出。
pub fn references(ui: Ui) -> impl IntoView {
    let open = signal(false);
    let rows = computed(move || {
        let Some(current) = ui.current() else {
            return Vec::new();
        };
        let shown = [
            relations::others(ui, &current),
            experience::others(ui, &current),
        ]
        .concat();
        ui.library.with(|library| {
            let mut seen: HashSet<_> = shown.into_iter().collect();
            library
                .references
                .iter()
                .filter(|item| item.target == current)
                .filter(|item| seen.insert(item.source.clone()))
                .filter_map(|item| Some((item.source.clone(), title_of(library, &item.source)?)))
                .collect::<Vec<_>>()
        })
    });
    when(
        move || !rows.with(Vec::is_empty),
        move || {
            column()
                .css(css! { width: 100%; padding: theme(space-xl) 0 0 0; gap: theme(space-xxs); })
                .children((
                    list_row(move || {
                        format!(
                            "另有 {} 处提到{}",
                            rows.with(Vec::len),
                            super::path_title(ui)
                        )
                    })
                    .css(css! { padding: 0 theme(space-xxxl); })
                    .on(move |_: &Activate| open.update(|open| *open = !*open)),
                    when(open, move || {
                        each(
                            rows,
                            |(entity, title)| (entity_key(entity), title.clone()),
                            |(entity, title)| {
                                super::line(
                                    title.clone(),
                                    super::linked(&title, &title),
                                    (),
                                    Msg::Open(entity),
                                )
                            },
                        )
                    }),
                ))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::Mention;

    fn query(text: &str) -> Option<String> {
        Mention::at(text, (text.len(), text.len())).map(|mention| mention.query)
    }

    #[test]
    fn a_mention_starts_at_the_last_at_sign() {
        assert_eq!(query("追查 @月光").as_deref(), Some("月光"));
        assert_eq!(query("@艾琳和@").as_deref(), Some(""));
        assert_eq!(query("追查 @月光 金属"), None);
        assert_eq!(query("写信到 me@example"), None);
        assert_eq!(query("没有引用"), None);
        assert_eq!(Mention::at("@月光", (0, 4)), None);
    }
}
