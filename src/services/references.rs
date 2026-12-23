//! 引用：正文里的以 `mention` 节点为准，字段里的由作者选定；对象改名时两处一起更新。

use rusqlite::{params, Connection};

use crate::domain::{
    entry::EntryRepository,
    entry_rich_text::rewrite_mentions,
    object_ref::{FieldLink, LinkField, ObjectRefRepository, LINK_FIELDS, MENTION_FIELD},
    relation::EntityRef,
};

use super::search::load_entity_title;

/// 保存对象后调用：重建它的正文引用，并把新名称写进引用它的正文和字段。
pub fn sync_object(connection: &Connection, entity: &EntityRef) -> rusqlite::Result<()> {
    sync_mentions(connection, entity)?;
    for reference in ObjectRefRepository::new(connection).list_target(entity)? {
        if reference.source == *entity {
            continue;
        }
        if reference.field == MENTION_FIELD {
            sync_mentions(connection, &reference.source)?;
        } else {
            write_target_title(connection, &reference.source, &reference.field, entity)?;
        }
    }
    Ok(())
}

/// 用 `links` 替换对象的全部字段引用，没有列出的字段只剩文字。
pub fn replace_links(
    connection: &Connection,
    project_id: &str,
    source: &EntityRef,
    links: &[FieldLink],
) -> rusqlite::Result<()> {
    let fields = LINK_FIELDS
        .iter()
        .filter(|field| field.source_type == source.entity_type);
    for field in fields {
        let link = links.iter().find(|link| link.field == field.name);
        set_link(
            connection,
            project_id,
            source,
            field.name,
            link.map(|link| &link.target),
        )?;
    }
    Ok(())
}

pub fn set_link(
    connection: &Connection,
    project_id: &str,
    source: &EntityRef,
    field: &str,
    target: Option<&EntityRef>,
) -> rusqlite::Result<()> {
    let allowed = LinkField::find(&source.entity_type, field)
        .is_some_and(|field| target.is_none_or(|target| field.accepts(target) && target != source));
    if !allowed {
        return Err(rusqlite::Error::InvalidQuery);
    }
    ObjectRefRepository::new(connection).replace(
        project_id,
        source,
        field,
        target.map(std::slice::from_ref).unwrap_or_default(),
    )?;
    match target {
        Some(target) => write_target_title(connection, source, field, target),
        None => Ok(()),
    }
}

/// 目标已删除时保留原来的文字。
fn write_target_title(
    connection: &Connection,
    source: &EntityRef,
    field: &str,
    target: &EntityRef,
) -> rusqlite::Result<()> {
    let title = load_entity_title(connection, &target.entity_type, &target.entity_id)?;
    if let Some((title, field)) = title.zip(LinkField::find(&source.entity_type, field)) {
        connection.execute(
            &format!(
                "UPDATE {} SET {} = ?1 WHERE id = ?2",
                field.table, field.name
            ),
            params![title, source.entity_id],
        )?;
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
