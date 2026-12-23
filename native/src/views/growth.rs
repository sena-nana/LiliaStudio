//! 右侧面板里的角色成长：当前特质、变化记录和新增记录。

use std::sync::Arc;

use ameya_core::domain::{character_trait_delta::CharacterTraitDeltaRecord, relation::EntityRef};
use nana_ui::{
    css,
    runtime::{
        view::{
            column, computed, each, number_input, row, settings_row, when, IntoView,
            NumberInputElExt, SettingsRowElExt, StorePath,
        },
        Activate, Icons, LengthSpec, SearchDropdownEvent,
    },
    theme::space,
};

use super::{
    action, body, buttons, captioned, field, form_block, group, line_field, list_row, muted,
    object_picker, primary, quiet, tool, Msg,
};
use crate::{
    forms::TraitFormStoreFields,
    ui::{entity_key, parse_entity, send, title_of, Kind, Ui},
};

pub fn growth(ui: Ui, character: EntityRef) -> impl IntoView {
    let id = character.entity_id;
    let state = computed({
        let id = id.clone();
        move || {
            ui.library.with(|library| {
                library
                    .growth
                    .states
                    .get(&id)
                    .map(|state| {
                        state
                            .values
                            .iter()
                            .map(|(name, value)| (name.clone(), signed(*value)))
                            .collect::<Vec<(String, String)>>()
                    })
                    .unwrap_or_default()
            })
        }
    });
    let records = computed(move || {
        ui.library.with(|library| {
            library
                .growth
                .records
                .iter()
                .filter(|record| record.character_id == id)
                .cloned()
                .collect::<Vec<CharacterTraitDeltaRecord>>()
        })
    });
    (
        when(
            move || state.with(|items| !items.is_empty()),
            move || {
                group(
                    "当前特质",
                    (),
                    each(
                        state,
                        |item| item.clone(),
                        |(name, value)| settings_row(Arc::<str>::from(name)).control(body(value)),
                    ),
                )
            },
        ),
        captioned(
            move || format!("变化记录 {}", records.with(Vec::len)),
            (),
            column()
                .css(css! { gap: theme(space-sm); width: 100%; })
                .children((
                    when(
                        move || records.with(Vec::is_empty) && !ui.trait_open.get(),
                        || {
                            row()
                                .css(css! { padding: 0 theme(space-xl); width: 100%; })
                                .children(muted(
                                    "还没有记录。写下事件如何改变角色，上方会累计出当前特质。",
                                ))
                        },
                    ),
                    each(
                        records,
                        |record| (record.id.clone(), record.updated_at.clone()),
                        move |record| change(ui, record),
                    )
                    .gap(space::XXS),
                    when(move || ui.trait_open.get(), move || trait_form(ui)),
                    action("添加变化", Msg::EditTrait(true))
                        .css(css! { width: 100%; })
                        .visible(move || !ui.trait_open.get()),
                )),
        ),
    )
}

fn change(ui: Ui, record: CharacterTraitDeltaRecord) -> impl IntoView {
    let event = Kind::Event.entity(&record.source_event_id);
    let source = ui
        .library
        .with(|library| title_of(library, &event))
        .unwrap_or_else(|| "已删除的事件".into());
    let note = [source, record.reason]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    list_row(format!("{} {}", record.trait_name, signed(record.delta)))
        .tools(tool(
            Icons::Close,
            "删除成长记录",
            Msg::DeleteTrait(record.id),
        ))
        .note(note)
        .on_cx(send::<_, Activate>(Msg::Open(event)))
}

fn trait_form(ui: Ui) -> impl IntoView {
    let form = ui.trait_form;
    let chosen = move || {
        form.event_id().with(|id| {
            id.as_ref()
                .map(|id| entity_key(&Kind::Event.entity(id)).into())
        })
    };
    form_block((
        line_field("特质", "例如：勇气", form.trait_name()),
        field(
            "变化",
            number_input()
                .label(Some(Arc::from("变化")))
                .width(Some(LengthSpec::Fill))
                .model(form.delta()),
        ),
        field(
            "起因事件",
            object_picker(ui, "选择事件", |kind, _| kind == Kind::Event, chosen).on(
                move |event: &SearchDropdownEvent| {
                    if let SearchDropdownEvent::Select(key) = event {
                        form.event_id()
                            .set(parse_entity(key).map(|entity| entity.entity_id));
                    }
                },
            ),
        ),
        line_field("原因", "这件事怎样改变了角色", form.reason()),
        buttons().children((
            quiet("取消", Msg::EditTrait(false)),
            primary("记录变化", Msg::SaveTrait),
        )),
    ))
}

fn signed(value: f32) -> String {
    format!("{:+}", (value * 100.0).round() / 100.0)
}
