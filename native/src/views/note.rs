//! 记一笔：第一行是名称，其余写进简介或正文。

use std::sync::Arc;

use ameya_core::{domain::relation::EntityRef, services::proposals::KnownObjects};
use nana_ui::{
    css,
    platform::KeyInput,
    runtime::{
        rich::RichText,
        view::{
            button, column, computed, dynamic, node_ref, row, select, signal, untrack,
            watch_effect, when, widget, El, IntoView, StorePath,
        },
        Activate, Button, Dialog, DialogCloseRequested, FocusWithinChanged, LengthSpec,
        SelectChanged, SelectOption,
    },
    ButtonKind, DialogClosePolicy, DialogCloseTrigger, DialogSize,
};

use super::{
    buttons, focus_first, focus_on_mount,
    mentions::{choosing, dismiss, faint, Prose},
    muted,
    object::title_editor,
    scroll,
};
use crate::{
    forms::NoteFormStoreFields,
    message::Msg,
    ui::{EditorKey, Kind, Paper, Shelf, Ui},
};

pub fn dialog(ui: Ui) -> impl IntoView {
    let paper = Dialog::new("记一笔")
        .size(DialogSize::capped(640.0, 92.0))
        .close_policy(DialogClosePolicy::requests_only());
    widget(paper)
        .bind(move |dialog| focus_first(dialog, ui.paper.title))
        .open(ui.noting)
        .on(move |request: &DialogCloseRequested| {
            // `Esc` 先收起 `@` 菜单，再关掉这张纸。
            if request.trigger == DialogCloseTrigger::Escape && choosing(ui) {
                dismiss(ui);
            } else {
                ui.noting.set(false);
            }
        })
        .title_content(name(ui, ui.paper))
        .body(
            column()
                .css(css! { width: 100%; height: 36vh; gap: theme(space-md); })
                .children((writing(ui, ui.paper), known_hint(ui))),
        )
        .footer(foot(ui))
}

pub fn compact(ui: Ui) -> impl IntoView {
    focus_on_mount(ui.mini_paper.title);
    column()
        .css(css! { width: 100%; height: 100%; gap: theme(space-md); padding: theme(space-md) theme(space-xxxl) theme(space-xl) theme(space-xxxl); })
        .children((
            name(ui, ui.mini_paper),
            writing(ui, ui.mini_paper),
            known_hint(ui),
            foot(ui),
        ))
}

/// 名称在前一行写完；粘贴了好几行时，后面的归入正文。
fn name(ui: Ui, paper: Paper) -> impl IntoView {
    let note = ui.note;
    watch_effect(move || {
        let text = note.title().get();
        if let Some((title, rest)) = text.split_once('\n') {
            if note.body().get_untracked().is_empty() {
                note.body().set(rest.trim_start().into());
                note.title().set(title.into());
            } else {
                note.title().set(text.replace('\n', " "));
            }
        }
    });
    title_editor(
        paper.title,
        note.title(),
        || "名称".into(),
        move |key| {
            let next = match (key.logical.0.as_ref(), commands(key)) {
                ("Enter", true) => EditorKey::Jot,
                ("Enter", false) => EditorKey::NoteBody,
                _ => return false,
            };
            ui.editor_key.set(Some(next));
            true
        },
    )
}

fn commands(key: &KeyInput) -> bool {
    key.modifiers.control || key.modifiers.meta
}

fn writing(ui: Ui, paper: Paper) -> impl IntoView {
    let content = ui.note.body();
    let focused = signal(false);
    let here = computed(move || focused.get());
    let (frame, page) = (node_ref(), node_ref());
    let prose = Prose {
        name: "内容",
        node: paper.body,
        frame,
        page,
        here,
    };
    let editor = prose
        .editor(
            ui,
            content,
            || None,
            move |key| {
                let done = key.logical.0.as_ref() == "Enter" && commands(key);
                if done {
                    ui.editor_key.set(Some(EditorKey::Jot));
                }
                done
            },
        )
        .bind(|view| view.style.layout_mut().min_height = Some(LengthSpec::Fill));
    scroll(
        column()
            .css(css! { width: 100%; min-height: 100%; position: relative; })
            .node_ref(frame)
            .on(move |event: &FocusWithinChanged| focused.set(event.focused))
            .children((
                editor,
                when(
                    move || content.with(RichText::is_empty),
                    || {
                        row()
                            .css(
                                css! { position: absolute; left: 0; top: 0; pointer-events: none; },
                            )
                            .children(faint("内容"))
                    },
                ),
                prose.menu(ui),
            )),
    )
    .node_ref(page)
}

/// 名称或别名已经有了的时候，默认接在那个对象后面。
pub fn existing(ui: Ui) -> Option<(EntityRef, String)> {
    let title = ui.note.title().get();
    if title.trim().is_empty() {
        return None;
    }
    ui.library.with(|library| {
        KnownObjects::new(library)
            .named(&title)
            .map(|(entity, title)| (entity.clone(), title.into()))
    })
}

fn known_hint(ui: Ui) -> impl IntoView {
    let known = computed(move || existing(ui));
    dynamic(known, |known| {
        known
            .as_ref()
            .map(|(_, title)| muted(format!("已有「{title}」")))
    })
}

fn foot(ui: Ui) -> impl IntoView {
    let known = computed(move || existing(ui));
    row()
        .css(css! { width: 100%; gap: theme(space-md); align-items: center; flex-shrink: 0; })
        .children((
            column()
                .css(css! { width: 120px; flex-shrink: 0; })
                .children(kind(ui)),
            dynamic(known, move |known| match known.clone() {
                None => buttons().children(jot(ui, "记下", None)).into_any(),
                Some((entity, _)) => buttons()
                    .children((
                        jot(ui, "另建一个", None).kind(ButtonKind::Subtle),
                        jot(ui, append_label(&entity), Some(entity)),
                    ))
                    .into_any(),
            }),
        ))
}

fn append_label(entity: &EntityRef) -> &'static str {
    match Kind::of(entity) {
        Some(Kind::Character) => "追加到简介",
        Some(Kind::Event) => "追加到经过",
        _ => "追加到正文",
    }
}

fn jot(ui: Ui, label: &'static str, target: Option<EntityRef>) -> El<Button> {
    let existing = target.is_some();
    button(label)
        .kind(ButtonKind::Primary)
        .disabled(move || !ui.note.with(|note| note.can_join(existing)))
        .on_cx(move |_, _: &Activate, cx| {
            cx.dispatch_program_all(Msg::Jot(target.clone()));
        })
}

/// 规则由主语、谓语和宾语组成，不从一段文字得到。
fn kind(ui: Ui) -> impl IntoView {
    let shelves = computed(move || {
        let mut shelves = ui.library.with(Shelf::all);
        shelves.retain(|shelf| shelf.kind != Kind::Axiom);
        shelves
    });
    select()
        .label(Some(Arc::from("类型")))
        .options(move || {
            shelves.with(|shelves| {
                shelves
                    .iter()
                    .map(|shelf| SelectOption::new(shelf.label(), shelf.label()))
                    .collect::<Vec<_>>()
            })
        })
        .value(move || {
            Some(Arc::from(
                ui.note.shelf().with(|shelf| shelf.label().to_string()),
            ))
        })
        .width(Some(LengthSpec::Fill))
        .on(move |event: &SelectChanged| {
            let chosen = untrack(|| {
                shelves.with(|shelves| {
                    shelves
                        .iter()
                        .find(|shelf| *shelf.label() == *event.value)
                        .cloned()
                })
            });
            if let Some(shelf) = chosen {
                ui.note.shelf().set(shelf);
            }
        })
}
