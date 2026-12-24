//! 搜索：左边只列名称，右边直接读所选对象，不用离开当前页面。

use std::sync::Arc;

use ameya_core::domain::relation::EntityRef;
use nana_ui::{
    css,
    runtime::{
        rich::RichText,
        view::{
            column, computed, dynamic, each, node_ref, on_mount, row, text_input, theme_signal,
            untrack, watch_effect, when, widget, Computed, El, IntoView, NodeRef,
            SidebarRowSlotsElExt,
        },
        Activate, Dialog, DialogToggled, Entity, LengthSpec, SemanticColorRole, SidebarRow, Text,
        TextChanged, TextInput, TextSubmitted,
    },
    theme::TypeRole,
    DialogSize,
};

use super::{
    action, focus_first, focus_on_mount, mentions, muted, object, reading_style, scroll,
    sidebar::active, title, typed,
};
use crate::{
    message::Msg,
    palette::{chapters_found, commands_found, objects_found, Found, Target},
    rich_convert::{mark_matches, tint_mentions, MentionColors},
    ui::{objects, title_of, Finder, Kind, Selection, Ui},
};

/// 命中的一段前后各读几段。
const CONTEXT_PARAGRAPHS: usize = 10;

pub fn dialog(ui: Ui) -> impl IntoView {
    let finder = ui.finder;
    let found = results(ui, finder, true, move || ui.searching.get());
    widget(Dialog::new("搜索与命令").size(DialogSize::capped(960.0, 92.0)))
        .bind(move |dialog| focus_first(dialog, finder.input))
        .open(ui.searching)
        .on_cx(move |_, event: &DialogToggled, _| {
            if !event.open {
                ui.searching.set(false);
            }
        })
        .title_content(input(finder, found, "搜索对象、章节或命令"))
        .body(
            row()
                .css(css! { width: 100%; height: 56vh; gap: theme(space-xxxl); align-items: stretch; })
                .children((
                    column()
                        .css(css! { width: 240px; height: 100%; flex-shrink: 0; })
                        .children(list(ui, finder, found)),
                    column()
                        .css(css! { flex-grow: 1; min-width: 0; height: 100%; })
                        .children(preview(ui, finder, found)),
                )),
        )
}

/// 小窗里上下排列，只找对象。
pub fn compact(ui: Ui) -> impl IntoView {
    let finder = ui.mini_finder;
    focus_on_mount(finder.input);
    let found = results(ui, finder, false, || true);
    column()
        .css(css! { width: 100%; height: 100%; padding: 0 theme(space-xl) theme(space-xl) theme(space-xl); gap: theme(space-md); })
        .children((
            input(finder, found, "搜索对象或章节"),
            column()
                .css(css! { width: 100%; max-height: 40%; flex-shrink: 0; padding: 0 0 theme(space-md) 0; })
                .children(list(ui, finder, found)),
            column()
                .css(css! { width: 100%; flex-grow: 1; min-height: 0; })
                .children(preview(ui, finder, found)),
        ))
}

fn results(
    ui: Ui,
    finder: Finder,
    commands: bool,
    shown: impl Fn() -> bool + Send + 'static,
) -> Computed<Vec<Found>> {
    let rows = computed(move || shown().then(|| ui.library.with(objects)));
    computed(move || {
        rows.with(|rows| {
            let Some(rows) = rows else {
                return Vec::new();
            };
            let query = finder.query.get();
            let recent = ui.recent.get();
            let mut found = ui.semantic.with(|(asked, semantic)| {
                let semantic: &[_] = if *asked == query { semantic } else { &[] };
                objects_found(&query, &recent, rows, semantic)
            });
            found.extend(
                ui.chapters
                    .with(|chapters| chapters_found(&query, chapters)),
            );
            if commands {
                found.extend(commands_found(&query));
            }
            found
        })
    })
}

fn chosen(finder: Finder, found: Computed<Vec<Found>>) -> Option<Target> {
    let selected = finder.selected.get();
    found.with(|found| found.get(selected).map(|item| item.target.clone()))
}

fn input(finder: Finder, found: Computed<Vec<Found>>, hint: &'static str) -> El<TextInput> {
    let node = finder.input;
    on_mount(move |cx| {
        let Some(id) = node.get_untracked() else {
            return;
        };
        let _ = cx.on_key(Entity::<TextInput>::from_stable_id(id), move |key| {
            let count = untrack(|| found.with(Vec::len));
            if count == 0 || !key.is_pressed() {
                return false;
            }
            let step = match key.logical.0.as_ref() {
                "ArrowDown" => 1,
                "ArrowUp" => count - 1,
                _ => return false,
            };
            finder.selected.update(|at| *at = (*at + step) % count);
            true
        });
    });
    text_input()
        .label(Some(Arc::from("搜索")))
        .placeholder(Arc::from(hint))
        .value(finder.query)
        .width(Some(LengthSpec::Fill))
        .node_ref(node)
        .on_cx(move |_, event: &TextChanged, cx| {
            let query = event.value.to_string();
            finder.selected.set(0);
            finder.query.set(query.clone());
            cx.dispatch_program_all(Msg::Search(query));
        })
        .on_cx(move |_, _: &TextSubmitted, cx| {
            if let Some(target) = chosen(finder, found) {
                cx.dispatch_program_all(Msg::Choose(target));
            }
        })
}

fn list(ui: Ui, finder: Finder, found: Computed<Vec<Found>>) -> impl IntoView {
    let page = node_ref();
    let rows = computed(move || found.get().into_iter().enumerate().collect::<Vec<_>>());
    column()
        .css(css! { width: 100%; max-height: 100%; min-height: 0; })
        .children((
            when(
                move || rows.with(Vec::is_empty) && !finder.query.with(String::is_empty),
                || muted("没有匹配的结果"),
            ),
            scroll(
                column()
                    .css(css! { width: 100%; gap: theme(space-xxs); })
                    .children(each(rows, Clone::clone, move |(index, item)| {
                        result(ui, finder, page, index, item)
                    })),
            )
            .node_ref(page),
        ))
}

/// 对象先选中再打开，命令直接执行。
fn result(ui: Ui, finder: Finder, page: NodeRef, index: usize, item: Found) -> impl IntoView {
    let node = node_ref();
    let selected = move || finder.selected.get() == index;
    watch_effect(move || {
        if let (true, Some(page), Some(node)) = (selected(), page.get(), node.get()) {
            ui.unseen.update(|unseen| unseen.push((page, node)));
        }
    });
    widget(SidebarRow::new(item.label).keep_tools(true))
        .node_ref(node)
        .bind(move |row| row.state = active(selected()))
        .tools(muted(item.hint.unwrap_or_default()))
        .on_cx(move |_, _: &Activate, cx| {
            let reads = !matches!(item.target, Target::Command(_));
            if reads && finder.selected.get_untracked() != index {
                finder.selected.set(index);
                cx.dispatch_program_all(Msg::FocusSearch);
            } else {
                cx.dispatch_program_all(Msg::Choose(item.target.clone()));
            }
        })
}

// ---- 预览 ----

#[derive(Clone, PartialEq)]
struct Preview {
    target: Target,
    title: String,
    state: String,
    passages: Vec<RichText>,
    /// 只在标签里找到时写出标签，说明为什么找到它。
    tags: String,
    query: String,
}

fn read(ui: Ui, entity: EntityRef, query: &str) -> Option<Preview> {
    let kind = Kind::of(&entity)?;
    let query = query.trim().to_lowercase();
    let selection = Selection::Existing(entity.clone());
    let (title, forms) = ui.library.with(|library| {
        Some((
            title_of(library, &entity)?,
            Ui::forms_for(library, Some(&selection)),
        ))
    })?;
    let happened = object::happened(ui, &entity, None);
    let base = ui.disputes.with(|disputes| {
        object::state(
            &forms,
            kind,
            object::disputed(disputes, Some(&entity)),
            &happened,
        )
    });
    let words: Vec<_> = std::iter::once(base)
        .chain(happened.into_iter().map(|(text, _)| text))
        .filter(|text| !text.is_empty())
        .collect();
    let state = if words.is_empty() {
        String::new()
    } else {
        format!("{}。", words.join("，"))
    };
    let tags = match kind {
        Kind::Entry => &forms.entry.tags,
        Kind::Character => &forms.character.tags,
        Kind::Event => &forms.event.tags,
        Kind::Axiom => &forms.axiom.tags,
    };
    let tagged = !query.is_empty() && tags.to_lowercase().contains(&query);
    Some(Preview {
        tags: if tagged { tags.clone() } else { String::new() },
        passages: forms
            .passages(kind)
            .into_iter()
            .map(|(_, text)| text.clone())
            .filter(|text| !text.text().trim().is_empty())
            .collect(),
        target: Target::Object(entity),
        title,
        state,
        query,
    })
}

/// 只读命中的地方和前后几段，打开后再看整章。
fn read_chapter(ui: Ui, id: &str, query: &str) -> Option<Preview> {
    let query = query.trim().to_lowercase();
    ui.chapters.with(|chapters| {
        let chapter = &chapters.iter().find(|item| item.chapter.id == id)?.chapter;
        let paragraphs: Vec<_> = chapter.body.lines().collect();
        let hit = paragraphs
            .iter()
            .position(|text| !hits(text, &query).is_empty())
            .unwrap_or(0);
        let from = hit.saturating_sub(CONTEXT_PARAGRAPHS);
        Some(Preview {
            target: Target::Chapter(id.into()),
            title: chapter.title.clone(),
            state: String::new(),
            passages: paragraphs[from..]
                .iter()
                .take(CONTEXT_PARAGRAPHS * 2 + 1)
                .map(|text| RichText::new(*text))
                .collect(),
            tags: String::new(),
            query: query.clone(),
        })
    })
}

fn preview(ui: Ui, finder: Finder, found: Computed<Vec<Found>>) -> impl IntoView {
    let theme = theme_signal();
    let shown = computed(move || match chosen(finder, found)? {
        Target::Object(entity) => finder.query.with(|query| read(ui, entity, query)),
        Target::Chapter(id) => finder.query.with(|query| read_chapter(ui, &id, query)),
        Target::Command(_) => None,
    });
    dynamic(shown, move |shown| {
        let shown = shown.clone()?;
        let (colors, mark) = theme.with(|theme| {
            let mark = theme.palette().accent_soft_pressed.as_rgba_array();
            (mentions::colors(theme), mark)
        });
        let page = node_ref();
        let hit = shown
            .passages
            .iter()
            .position(|text| !hits(text.text(), &shown.query).is_empty());
        let passages = shown.passages.iter().enumerate().map(|(index, text)| {
            let node = node_ref();
            if Some(index) == hit {
                ui.reveal(page, node);
            }
            passage(text, &shown.query, colors, mark)
                .node_ref(node)
                .into_any()
        });
        Some(
            scroll(
                column()
                    .css(css! { width: 100%; gap: theme(space-md); padding: 0 theme(space-md) theme(space-xl) 0; })
                    .children((
                        row()
                            .css(css! { width: 100%; gap: theme(space-md); align-items: center; })
                            .children((
                                column()
                                    .css(css! { flex-grow: 1; min-width: 0; })
                                    .children(title(shown.title.clone())),
                                action("打开", Msg::Choose(shown.target.clone())),
                            )),
                        [&shown.state, &shown.tags]
                            .into_iter()
                            .filter(|text| !text.is_empty())
                            .map(|text| {
                                typed(text.clone(), TypeRole::CardTitle, SemanticColorRole::Muted)
                                    .into_any()
                            })
                            .collect::<Vec<_>>(),
                        passages.collect::<Vec<_>>(),
                    )),
            )
            .css(css! { height: 100%; })
            .node_ref(page),
        )
    })
}

fn passage(text: &RichText, query: &str, colors: MentionColors, mark: [f32; 4]) -> El<Text> {
    let mut text = tint_mentions(text, colors);
    let matches = hits(text.text(), query);
    mark_matches(&mut text, matches, mark);
    widget(Text::new("").content(text).style(reading_style())).css(css! { white-space: pre-wrap; })
}

/// `query` 须为小写。转成小写可能改变字节长度，所以逐字比较。
fn hits(text: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    let mut found: Vec<std::ops::Range<usize>> = Vec::new();
    if query.is_empty() {
        return found;
    }
    for (start, _) in text.char_indices() {
        if found.last().is_some_and(|last| start < last.end) {
            continue;
        }
        let mut wanted = query.chars();
        let mut end = start;
        let matched = 'text: {
            for letter in text[start..].chars() {
                if wanted.as_str().is_empty() {
                    break;
                }
                for lower in letter.to_lowercase() {
                    if wanted.next() != Some(lower) {
                        break 'text false;
                    }
                }
                end += letter.len_utf8();
            }
            wanted.as_str().is_empty()
        };
        if matched {
            found.push(start..end);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::hits;

    #[test]
    fn every_occurrence_is_marked_whatever_its_case() {
        let marked = |text: &str, query: &str| -> Vec<String> {
            hits(text, query)
                .into_iter()
                .map(|range| text[range].into())
                .collect()
        };
        assert_eq!(marked("城墙下的城墙", "城墙"), ["城墙", "城墙"]);
        assert_eq!(marked("İ Ameya 和 AMEYA", "ameya"), ["Ameya", "AMEYA"]);
        assert_eq!(marked("aaa", "aa"), ["aa"]);
        assert!(marked("城", "城墙").is_empty());
        assert!(marked("城墙", "").is_empty());
    }
}
