//! 引用：正文里的以 `mention` 节点为准，字段里的由作者选定；对象改名时两处一起更新。

use rusqlite::{params, Connection, OptionalExtension};

use crate::domain::{
    entry_rich_text::rewrite_mentions,
    object_ref::{
        text_columns, FieldLink, LinkField, ObjectRefRepository, LINK_FIELDS, MENTION_FIELD,
    },
    relation::EntityRef,
    state_change::StateChangeRepository,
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
    if let Some(title) = load_entity_title(connection, &entity.entity_type, &entity.entity_id)? {
        StateChangeRepository::new(connection).rename_target(entity, &title)?;
    }
    Ok(())
}

/// 正文、字段、参与者、变化或规则的起止里用到 `target` 的对象，不重复。
pub fn referring_objects(
    connection: &Connection,
    target: &EntityRef,
) -> rusqlite::Result<Vec<EntityRef>> {
    let mut statement = connection.prepare(
        "SELECT source_type, source_id FROM object_refs
         WHERE target_type = ?1 AND target_id = ?2
         UNION
         SELECT 'event', event_id FROM event_participants
         WHERE entity_type = ?1 AND entity_id = ?2
         UNION
         SELECT 'event', event_id FROM state_changes
         WHERE (entity_type = ?1 AND entity_id = ?2) OR (target_type = ?1 AND target_id = ?2)
         UNION
         SELECT 'axiom', id FROM axioms
         WHERE ?1 = 'event' AND (start_event_id = ?2 OR end_event_id = ?2)",
    )?;
    let sources = statement
        .query_map(params![target.entity_type, target.entity_id], |row| {
            Ok(EntityRef {
                entity_type: row.get(0)?,
                entity_id: row.get(1)?,
            })
        })?
        .collect();
    sources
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
    let mut targets = Vec::new();
    let project_id = rewrite_documents(connection, source, |target, label| {
        targets.push(target.clone());
        let title = load_entity_title(connection, &target.entity_type, &target.entity_id)?;
        Ok(Some((
            target.clone(),
            title.unwrap_or_else(|| label.into()),
        )))
    })?;
    match project_id {
        Some(project_id) => ObjectRefRepository::new(connection).replace(
            &project_id,
            source,
            MENTION_FIELD,
            &targets,
        ),
        None => Ok(()),
    }
}

/// 逐个改写对象长文字里的引用，规则同 [`rewrite_mentions`]，不改变最近修改时间。
/// 返回对象所属的项目，对象不存在时为空。
pub fn rewrite_documents(
    connection: &Connection,
    source: &EntityRef,
    mut rewrite: impl FnMut(&EntityRef, &str) -> rusqlite::Result<Option<(EntityRef, String)>>,
) -> rusqlite::Result<Option<String>> {
    let Some((table, columns)) = text_columns(&source.entity_type) else {
        return Ok(None);
    };
    let id = &source.entity_id;
    let found = connection
        .query_row(
            &format!(
                "SELECT project_id, {} FROM {table} WHERE id = ?1",
                columns.join(", ")
            ),
            [id],
            |row| {
                let documents = (0..columns.len())
                    .map(|index| row.get::<_, String>(index + 1))
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((row.get::<_, String>(0)?, documents))
            },
        )
        .optional()?;
    let Some((project_id, documents)) = found else {
        return Ok(None);
    };
    for (column, document) in columns.iter().zip(documents) {
        let mut failure = None;
        let rewritten = rewrite_mentions(&document, |target, label| {
            rewrite(target, label).unwrap_or_else(|error| {
                failure = Some(error);
                Some((target.clone(), label.into()))
            })
        });
        if let Some(error) = failure {
            return Err(error);
        }
        if let Some(rewritten) = rewritten {
            connection.execute(
                &format!("UPDATE {table} SET {column} = ?2 WHERE id = ?1"),
                params![id, rewritten],
            )?;
        }
    }
    Ok(Some(project_id))
}
