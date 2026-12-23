//! `@` 引用：正文的 `mention` 节点是唯一来源，引用表和节点里的名称在保存时由它同步。

use rusqlite::Connection;

use crate::domain::{
    entry::EntryRepository,
    entry_rich_text::rewrite_mentions,
    object_ref::{ObjectRefRepository, MENTION_FIELD},
    relation::EntityRef,
};

use super::search::load_entity_title;

/// 保存对象后调用：重建它的引用，并把新名称写进引用它的正文。
pub fn sync_object(connection: &Connection, entity: &EntityRef) -> rusqlite::Result<()> {
    sync_mentions(connection, entity)?;
    for reference in ObjectRefRepository::new(connection).list_target(entity)? {
        if reference.field == MENTION_FIELD && reference.source != *entity {
            sync_mentions(connection, &reference.source)?;
        }
    }
    Ok(())
}

pub fn sync_mentions(connection: &Connection, source: &EntityRef) -> rusqlite::Result<()> {
    // 目前只有词条的正文是富文本。
    if source.entity_type != "entry" {
        return Ok(());
    }
    let entries = EntryRepository::new(connection);
    let Some(entry) = entries.get(&source.entity_id)? else {
        return Ok(());
    };
    let mut targets = Vec::new();
    let mut failure = None;
    let mut refresh = |document: &str| {
        rewrite_mentions(document, |target, label| {
            targets.push(target.clone());
            let title = load_entity_title(connection, &target.entity_type, &target.entity_id)
                .unwrap_or_else(|error| {
                    failure = Some(error);
                    None
                });
            Some((target.clone(), title.unwrap_or_else(|| label.into())))
        })
    };
    let (summary, body) = (refresh(&entry.summary), refresh(&entry.body));
    if let Some(error) = failure {
        return Err(error);
    }
    if summary.is_some() || body.is_some() {
        entries.set_documents(
            &entry.id,
            summary.as_ref().unwrap_or(&entry.summary),
            body.as_ref().unwrap_or(&entry.body),
        )?;
    }
    ObjectRefRepository::new(connection).replace(&entry.project_id, source, MENTION_FIELD, &targets)
}
