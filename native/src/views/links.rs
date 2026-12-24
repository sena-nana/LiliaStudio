//! 可以引用对象的单行字段：输入时在下方列出同名对象，选中后跟随对方改名。

use std::sync::Arc;

use ameya_core::domain::{
    object_ref::{FieldLink, LinkField},
    relation::EntityRef,
};
use nana_ui::{
    css, icons_tabler as tabler,
    runtime::{
        view::{column, computed, each, row, signal, text_input, when, IntoView, StorePath},
        Activate, LengthSpec, TextChanged,
    },
};

use super::{field as form_field, list_row, object::writing, property, tool, Msg};
use crate::ui::{matching, title_of, Kind, Ui};

const ROWS: usize = 3;

pub fn property_link(
    ui: Ui,
    placeholder: &'static str,
    field: &'static LinkField,
    value: impl StorePath<Value = String>,
    links: impl StorePath<Value = Vec<FieldLink>>,
) -> impl IntoView {
    let label = field.label;
    let typed = signal(false);
    let target = computed(move || {
        links.with(|links| {
            links
                .iter()
                .find(|link| link.field == field.name)
                .map(|link| link.target.clone())
        })
    });
    let writing_here = move || {
        ui.writing.with(|writing| {
            writing
                .as_ref()
                .is_some_and(|writing| writing.field == label)
        })
    };
    let found = computed(move || {
        let query = value.get().trim().to_lowercase();
        if query.is_empty() || !typed.get() || !writing_here() || target.with(Option::is_some) {
            return Vec::new();
        }
        let mut found = matching(ui, &query, ui.current().as_ref());
        found.retain(|row| field.accepts(&row.entity));
        found.truncate(ROWS);
        found
    });
    let input = text_input()
        .label(Some(Arc::from(label)))
        .placeholder(Arc::from(placeholder))
        .width(Some(LengthSpec::Fill))
        .value(move || value.get())
        .on(move |event: &TextChanged| {
            typed.set(true);
            value.set(event.value.to_string());
            if target.with(Option::is_some) {
                links.update(|links| links.retain(|link| link.field != field.name));
            }
        });
    let open = move |target: EntityRef| {
        let title = ui
            .library
            .with_untracked(|library| title_of(library, &target))?;
        Some(tool(
            tabler::LINK,
            format!("打开 {title}"),
            Msg::Open(target),
        ))
    };
    property(
        label,
        writing(
            ui,
            label,
            column()
                .css(css! { width: 100%; gap: theme(space-xxs); })
                .children((
                    row()
                        .css(css! { width: 100%; gap: theme(space-xs); align-items: center; })
                        .children((
                            column()
                                .css(css! { flex-grow: 1; flex-basis: 0; min-width: 0; })
                                .children(input),
                            each(
                                computed(move || target.get().into_iter().collect::<Vec<_>>()),
                                Clone::clone,
                                open,
                            ),
                        )),
                    when(
                        move || !found.with(Vec::is_empty),
                        move || {
                            column()
                                .css(css! { width: 100%; gap: theme(space-xxs); })
                                .children(each(found, Clone::clone, move |row| {
                                    let (entity, title) = (row.entity, row.title.clone());
                                    list_row(row.title).on(move |_: &Activate| {
                                        value.set(title.clone());
                                        links.update(|links| {
                                            links.push(FieldLink {
                                                field: field.name.into(),
                                                target: entity.clone(),
                                            });
                                        });
                                    })
                                }))
                        },
                    ),
                )),
        ),
    )
}

/// 表单里可以写文字，也可以选一个已有对象的一项。
pub fn link_input(
    ui: Ui,
    label: &'static str,
    placeholder: &'static str,
    kinds: &'static [Kind],
    value: impl StorePath<Value = String>,
    target: impl StorePath<Value = Option<EntityRef>>,
) -> impl IntoView {
    let typed = signal(false);
    let found = computed(move || {
        let query = value.get().trim().to_lowercase();
        if query.is_empty() || !typed.get() || target.with(Option::is_some) {
            return Vec::new();
        }
        let mut found = matching(ui, &query, None);
        found.retain(|row| kinds.contains(&row.kind));
        found.truncate(ROWS);
        found
    });
    let input = text_input()
        .label(Some(Arc::from(label)))
        .placeholder(Arc::from(placeholder))
        .width(Some(LengthSpec::Fill))
        .value(move || value.get())
        .on(move |event: &TextChanged| {
            typed.set(true);
            value.set(event.value.to_string());
            target.set(None);
        });
    column()
        .css(css! { width: 100%; gap: theme(space-xxs); })
        .children((
            form_field(label, input),
            each(found, Clone::clone, move |row| {
                let (entity, title) = (row.entity, row.title.clone());
                list_row(row.title).on(move |_: &Activate| {
                    value.set(title.clone());
                    target.set(Some(entity.clone()));
                })
            }),
        ))
}
