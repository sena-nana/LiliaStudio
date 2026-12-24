//! 一次修改多个对象。撤销只还原这次改动的字段，不影响之后写下的内容。

use rusqlite::Connection;

use crate::domain::{
    axiom::{is_rumor, AxiomRepository, RUMOR},
    character::CharacterRepository,
    entry::EntryRepository,
    event::EventRepository,
    relation::{EntityRef, EventSpan, RelationRepository},
};

use super::{
    history::{drop_references, edit_object, revert_edit, ObjectContent, ObjectEdit},
    references::referring_objects,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchChange {
    AddTag(String),
    /// 只对词条有效。
    SetEntryType(String),
    /// 把规则改为传闻，只对规则有效。
    Doubt,
    /// 去掉其他对象对它们的引用、关系和参与记录，正文里的名称保留。
    Detach,
    Delete,
}

/// 实际发生的改动，用来撤销。
#[derive(Debug, Clone, PartialEq)]
pub enum BatchUndo {
    RemoveTag(String, Vec<EntityRef>),
    /// 每个词条原来的类型。
    SetEntryTypes(Vec<(EntityRef, String)>),
    /// 每条规则原来的确定度。
    SetCertainties(Vec<(EntityRef, f64)>),
    Reattach {
        edits: Vec<ObjectEdit>,
        relations: Vec<String>,
        /// 起止原本是这个对象的关系。
        spans: Vec<(String, EventSpan)>,
    },
    Restore(Vec<EntityRef>),
}

impl BatchUndo {
    /// 改动了几个对象。
    pub fn len(&self) -> usize {
        match self {
            Self::RemoveTag(_, entities) | Self::Restore(entities) => entities.len(),
            Self::SetEntryTypes(entries) => entries.len(),
            Self::SetCertainties(rules) => rules.len(),
            Self::Reattach {
                edits,
                relations,
                spans,
            } => edits.len() + relations.len() + spans.len(),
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
        BatchChange::Doubt => {
            let mut previous = Vec::new();
            for entity in entities {
                let mut before = None;
                edit_object(connection, entity, |content| {
                    before = certainty(content)
                        .filter(|value| !is_rumor(**value))
                        .map(|value| std::mem::replace(value, RUMOR));
                    before.is_some()
                })?;
                previous.extend(before.map(|before| (entity.clone(), before)));
            }
            Ok(BatchUndo::SetCertainties(previous))
        }
        BatchChange::Detach => {
            let mut edits = Vec::new();
            let mut dropped = Vec::new();
            let mut spans = Vec::new();
            let relations = RelationRepository::new(connection);
            for entity in entities {
                for source in referring_objects(connection, entity)? {
                    edits.extend(drop_references(connection, &source, entity)?);
                }
                for relation in relations.list_linked(entity)? {
                    relations.soft_delete(&relation.id)?;
                    dropped.push(relation.id);
                }
                if entity.entity_type == "event" {
                    for relation in relations.list_bounded(&entity.entity_id)? {
                        let mut span = relation.span.clone();
                        span.forget(&entity.entity_id);
                        relations.set_span(&relation.id, &span)?;
                        spans.push((relation.id, relation.span));
                    }
                }
            }
            Ok(BatchUndo::Reattach {
                edits,
                relations: dropped,
                spans,
            })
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
        BatchUndo::SetCertainties(rules) => {
            for (entity, before) in rules {
                edit_object(connection, entity, |content| {
                    certainty(content)
                        .filter(|value| is_rumor(**value))
                        .map(|value| *value = *before)
                        .is_some()
                })?;
            }
        }
        BatchUndo::Reattach {
            edits,
            relations,
            spans,
        } => {
            for (relation, span) in spans.iter().rev() {
                RelationRepository::new(connection).set_span(relation, span)?;
            }
            for edit in edits.iter().rev() {
                revert_edit(connection, edit)?;
            }
            for relation in relations {
                RelationRepository::new(connection).restore(relation)?;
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
        ObjectContent::Event(item, ..) => &mut item.tags,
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

fn certainty(content: &mut ObjectContent) -> Option<&mut f64> {
    match content {
        ObjectContent::Axiom(item) => Some(&mut item.certainty),
        _ => None,
    }
}
