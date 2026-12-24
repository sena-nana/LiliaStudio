//! 一次修改多个对象。撤销只还原这次改动的字段，不影响之后写下的内容。

use rusqlite::Connection;

use crate::domain::{
    axiom::AxiomRepository, character::CharacterRepository, entry::EntryRepository,
    event::EventRepository, relation::EntityRef,
};

use super::history::{edit_object, ObjectContent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchChange {
    AddTag(String),
    /// 只对词条有效。
    SetEntryType(String),
    Delete,
}

/// 实际发生的改动，用来撤销。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchUndo {
    RemoveTag(String, Vec<EntityRef>),
    /// 每个词条原来的类型。
    SetEntryTypes(Vec<(EntityRef, String)>),
    Restore(Vec<EntityRef>),
}

impl BatchUndo {
    /// 改动了几个对象。
    pub fn len(&self) -> usize {
        match self {
            Self::RemoveTag(_, entities) | Self::Restore(entities) => entities.len(),
            Self::SetEntryTypes(entries) => entries.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub fn change_objects(
    connection: &Connection,
    entities: &[EntityRef],
    change: &BatchChange,
) -> rusqlite::Result<BatchUndo> {
    match change {
        BatchChange::AddTag(tag) => {
            let mut tagged = Vec::new();
            for entity in entities {
                let changed = edit_object(connection, entity, |content| {
                    let tags = tags(content);
                    let missing = !tags.contains(tag);
                    if missing {
                        tags.push(tag.clone());
                    }
                    missing
                })?;
                if changed {
                    tagged.push(entity.clone());
                }
            }
            Ok(BatchUndo::RemoveTag(tag.clone(), tagged))
        }
        BatchChange::SetEntryType(entry_type) => {
            let mut previous = Vec::new();
            for entity in entities {
                let mut before = String::new();
                if edit_object(connection, entity, |content| {
                    before = set_entry_type(content, entry_type);
                    before != *entry_type
                })? {
                    previous.push((entity.clone(), before));
                }
            }
            Ok(BatchUndo::SetEntryTypes(previous))
        }
        BatchChange::Delete => {
            for entity in entities {
                delete_object(connection, entity)?;
            }
            Ok(BatchUndo::Restore(entities.to_vec()))
        }
    }
}

pub fn undo_change(connection: &Connection, undo: &BatchUndo) -> rusqlite::Result<()> {
    match undo {
        BatchUndo::RemoveTag(tag, entities) => {
            for entity in entities {
                edit_object(connection, entity, |content| {
                    let tags = tags(content);
                    let count = tags.len();
                    tags.retain(|item| item != tag);
                    tags.len() != count
                })?;
            }
        }
        BatchUndo::SetEntryTypes(entries) => {
            for (entity, entry_type) in entries {
                edit_object(connection, entity, |content| {
                    set_entry_type(content, entry_type) != *entry_type
                })?;
            }
        }
        BatchUndo::Restore(entities) => {
            for entity in entities {
                restore_object(connection, entity)?;
            }
        }
    }
    Ok(())
}

pub fn delete_object(connection: &Connection, entity: &EntityRef) -> rusqlite::Result<()> {
    let id = &entity.entity_id;
    match entity.entity_type.as_str() {
        "entry" => EntryRepository::new(connection).soft_delete(id),
        "character" => CharacterRepository::new(connection).soft_delete(id),
        "event" => EventRepository::new(connection).soft_delete(id),
        "axiom" => AxiomRepository::new(connection).soft_delete(id),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}

pub fn restore_object(connection: &Connection, entity: &EntityRef) -> rusqlite::Result<()> {
    let id = &entity.entity_id;
    match entity.entity_type.as_str() {
        "entry" => EntryRepository::new(connection).restore(id),
        "character" => CharacterRepository::new(connection).restore(id),
        "event" => EventRepository::new(connection).restore(id),
        "axiom" => AxiomRepository::new(connection).restore(id),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}

fn tags(content: &mut ObjectContent) -> &mut Vec<String> {
    match content {
        ObjectContent::Entry(item) => &mut item.tags,
        ObjectContent::Character(item) => &mut item.tags,
        ObjectContent::Event(item, _) => &mut item.tags,
        ObjectContent::Axiom(item) => &mut item.tags,
    }
}

/// 返回原来的类型；不是词条时不改动，返回传入的类型。
fn set_entry_type(content: &mut ObjectContent, entry_type: &str) -> String {
    match content {
        ObjectContent::Entry(item) => std::mem::replace(&mut item.entry_type, entry_type.into()),
        _ => entry_type.into(),
    }
}
