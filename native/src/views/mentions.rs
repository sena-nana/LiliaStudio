//! 正文编辑器和 `@` 引用：输入 `@` 后在正文框底部列出对象，
//! 选中的对象由 `app.rs` 插入，这里只维护正在输入的引用。

use ameya_core::domain::relation::EntityRef;
use nana_ui::{
    code_editor::{RichTextEditor, RichTextEditorEvent},
    css,
    runtime::{
        rich::OBJECT_REPLACEMENT,
        view::{
            column, computed, each, on_mount, theme_signal, when, widget, IntoView, NodeRef,
            StorePath,
        },
        Activate, Card, Entity,
    },
    theme::RadiusTier,
    CardKind, CompiledTheme,
};

use super::{captioned, list_row, muted, Msg};
use crate::{
    forms::{EntryFormStoreFields, FormsStoreFields},
    rich_convert::{end_headings_at_line_breaks, tint_mentions, untint_mentions},
    ui::{entity_key, objects, send, title_of, Kind, Ui},
};

const MENU_ROWS: usize = 5;
const QUERY_CHARS: usize = 20;

/// 光标前正在输入的 `@名称`，`start` 是 `@` 的字节位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    pub start: usize,
    pub end: usize,
    pub query: String,
    pub selected: usize,
    pub dismissed: bool,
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
            query: query.to_lowercase(),
            selected: 0,
            dismissed: false,
        })
    }
}

/// 名称或别名符合的对象，名称以输入开头的排在前面。规则没有名称，不能引用。
pub fn candidates(ui: Ui) -> Vec<(EntityRef, String, &'static str)> {
    let Some(mention) = ui.mention.get().filter(|mention| !mention.dismissed) else {
        return Vec::new();
    };
    let current = ui.current();
    let query = &mention.query;
    ui.library.with(|library| {
        let alias = |entity: &EntityRef| {
            library.characters.iter().any(|character| {
                character.id == entity.entity_id
                    && character
                        .aliases
                        .iter()
                        .any(|alias| alias.to_lowercase().contains(query))
            })
        };
        let mut found: Vec<_> = objects(library)
            .into_iter()
            .filter(|row| row.kind != Kind::Axiom && Some(&row.entity) != current.as_ref())
            .filter(|row| row.title.to_lowercase().contains(query) || alias(&row.entity))
            .collect();
        found.sort_by_key(|row| !row.title.to_lowercase().starts_with(query));
        found.truncate(MENU_ROWS);
        found
            .into_iter()
            .map(|row| (row.entity, row.title, row.kind.label()))
            .collect()
    })
}

pub fn ink(theme: &CompiledTheme) -> [f32; 4] {
    let color = theme.palette().accent_on_soft;
    [color.r, color.g, color.b, color.a]
}

pub fn body(ui: Ui) -> impl IntoView {
    let content = ui.forms.entry().body();
    let theme = theme_signal();
    ui.mention.set(None);
    let initial = content.get_untracked();
    let node: NodeRef = ui.body_editor;
    on_mount(move |cx| {
        let Some(id) = node.get_untracked() else {
            return;
        };
        let entity = Entity::<RichTextEditor>::from_stable_id(id);
        let _ = cx.on_key(entity, move |key| {
            key.is_pressed() && menu_key(ui, key.logical.0.as_ref())
        });
    });
    let editor = widget(
        RichTextEditor::new(initial)
            .accessible_name("正文")
            .style(super::filled()),
    )
    .node_ref(node)
    .bind(move |view| {
        let ink = theme.with(|theme| ink(theme));
        view.value = tint_mentions(&view.value, ink);
    })
    .on_cx(move |view, event: &RichTextEditorEvent, _| {
        if let RichTextEditorEvent::Changed(_) = event {
            end_headings_at_line_breaks(&mut view.value);
            content.set(untint_mentions(&view.value));
        }
        track(ui, Mention::at(view.value.text(), view.selection()));
    });
    let options = computed(move || candidates(ui));
    let selected = move || {
        ui.mention
            .with(|item| item.as_ref().map_or(0, |m| m.selected))
    };
    let menu = move || {
        ui.mention_unseen.set(true);
        column()
            .css(css! { width: 100%; flex-shrink: 0; padding: theme(space-xs); gap: theme(space-xxs); })
            .node_ref(ui.mention_menu)
            .children(each(
                computed(move || options.get().into_iter().enumerate().collect::<Vec<_>>()),
                |row: &(usize, (EntityRef, String, &str))| row.clone(),
                move |(index, (entity, title, kind))| {
                    list_row(title)
                        .note(kind)
                        .selected(move || selected() == index)
                        .on_cx(send::<_, Activate>(Msg::InsertMention(entity)))
                },
            ))
    };
    captioned(
        "正文",
        muted("输入 @ 引用对象"),
        widget(Card::new().kind(CardKind::Outlined).radius(RadiusTier::Md))
            .children(
                column().css(css! { width: 100%; height: 100%; }).children((
                    column()
                        .css(css! { width: 100%; flex-grow: 1; flex-basis: 0; min-height: 0; })
                        .children(editor),
                    when(move || !options.with(Vec::is_empty), menu),
                )),
            )
            .css(css! { width: 100%; height: 360px; }),
    )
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
    if next != previous {
        ui.mention.set(next);
    }
}

fn menu_key(ui: Ui, key: &str) -> bool {
    let count = candidates(ui).len();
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
    match key {
        "ArrowDown" => change(&|item| item.selected = (item.selected + 1) % count),
        "ArrowUp" => change(&|item| item.selected = (item.selected + count - 1) % count),
        "Enter" | "Tab" => ui.mention_chosen.set(true),
        "Escape" => change(&|item| item.dismissed = true),
        _ => return false,
    }
    true
}

/// 正文引用的对象，以及提到当前对象的词条。
pub fn references(ui: Ui) -> impl IntoView {
    let listed = move |outgoing: bool| {
        computed(move || {
            let Some(current) = ui.current() else {
                return Vec::new();
            };
            ui.library.with(|library| {
                library
                    .references
                    .iter()
                    .filter_map(|item| {
                        let (own, other) = if outgoing {
                            (&item.source, &item.target)
                        } else {
                            (&item.target, &item.source)
                        };
                        let title = (*own == current).then(|| title_of(library, other))??;
                        Some((other.clone(), title))
                    })
                    .collect::<Vec<_>>()
            })
        })
    };
    let section = move |name: &'static str, outgoing: bool| {
        let rows = listed(outgoing);
        when(
            move || !rows.with(Vec::is_empty),
            move || {
                captioned(
                    move || format!("{name} {}", rows.with(Vec::len)),
                    (),
                    column()
                        .css(css! { width: 100%; gap: theme(space-xxs); })
                        .children(each(
                            rows,
                            |(entity, title)| (entity_key(entity), title.clone()),
                            |(entity, title)| {
                                list_row(title).on_cx(send::<_, Activate>(Msg::Open(entity)))
                            },
                        )),
                )
            },
        )
    };
    (section("正文引用", true), section("被引用", false))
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
