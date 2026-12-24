//! 对象的保存与版本历史。所有写入对象内容的操作都经过 [`write_object`]，
//! 因此每次修改之前的内容都能找回。

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};

use crate::domain::{
    axiom::{is_rumor, AxiomDraft, AxiomRepository},
    character::{CharacterDraft, CharacterRepository},
    entry::{EntryDraft, EntryRepository},
    entry_rich_text::{entry_rich_text_to_plain_text, rewrite_mentions},
    event::{EventDraft, EventParticipantDraft, EventRepository},
    object_ref::{FieldLink, ObjectRef, ObjectRefRepository, MENTION_FIELD},
    relation::{EntityRef, EventSpan},
    shared::{decode_json, encode_json, new_id, now, timestamp},
    state_change::{StateChange, StateChangeRepository},
};

use super::{
    references::{replace_links, set_link, sync_object},
    search::load_entity_title,
    timeline::describe,
};

/// 这段时间内的连续修改合并为一个版本。
const MERGE_WINDOW: Duration = Duration::minutes(10);
const KEPT_VERSIONS: i64 = 100;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum ObjectContent {
    Entry(EntryDraft),
    Character(CharacterDraft),
    Event(
        EventDraft,
        Vec<EventParticipantDraft>,
        #[serde(default)] Vec<StateChange>,
    ),
    Axiom(AxiomDraft),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ObjectSnapshot {
    pub content: ObjectContent,
    pub links: Vec<FieldLink>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionSource {
    Edit,
    Restore,
}

impl VersionSource {
    fn slug(self) -> &'static str {
        match self {
            Self::Edit => "edit",
            Self::Restore => "restore",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObjectVersion {
    pub id: String,
    pub created_at: String,
    pub restored: bool,
    /// 相对上一个版本改动的字段；最早的版本为空。
    pub changed: Vec<&'static str>,
    /// 与现在不同的字段，以及它们在这个版本里的内容。
    pub differs: Vec<(&'static str, String)>,
}

pub fn write_object(
    connection: &Connection,
    id: Option<&str>,
    snapshot: ObjectSnapshot,
    source: VersionSource,
) -> rusqlite::Result<EntityRef> {
    let ObjectSnapshot { content, links } = snapshot;
    if let Some(id) = id {
        keep_first_version(connection, &content.entity(id))?;
    }
    let (project_id, entity) = content.write(connection, id)?;
    replace_links(connection, &project_id, &entity, &links)?;
    sync_object(connection, &entity)?;
    record(connection, &project_id, &entity, source)?;
    Ok(entity)
}

/// 修改一个对象的内容；`change` 返回是否真的改了，没改就不写入。
pub fn edit_object(
    connection: &Connection,
    entity: &EntityRef,
    change: impl FnOnce(&mut ObjectContent) -> bool,
) -> rusqlite::Result<bool> {
    let Some((_, mut snapshot, _)) = capture(connection, entity)? else {
        return Ok(false);
    };
    let changed = change(&mut snapshot.content);
    if changed {
        write_object(
            connection,
            Some(&entity.entity_id),
            snapshot,
            VersionSource::Edit,
        )?;
    }
    Ok(changed)
}

/// 对象在一次修改前后的内容。
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectEdit {
    pub entity: EntityRef,
    before: ObjectSnapshot,
    after: ObjectSnapshot,
}

/// 修改一个对象，并记下前后的内容用来撤销；没有变化时返回空。
pub fn edit_reversibly(
    connection: &Connection,
    entity: &EntityRef,
    change: impl FnOnce(&mut ObjectSnapshot),
) -> rusqlite::Result<Option<ObjectEdit>> {
    let Some((_, before, _)) = capture(connection, entity)? else {
        return Ok(None);
    };
    let mut after = before.clone();
    change(&mut after);
    if after == before {
        return Ok(None);
    }
    write_object(
        connection,
        Some(&entity.entity_id),
        after,
        VersionSource::Edit,
    )?;
    Ok(
        capture(connection, entity)?.map(|(_, after, _)| ObjectEdit {
            entity: entity.clone(),
            before,
            after,
        }),
    )
}

/// 去掉一个对象里对 `target` 的全部引用：正文和字段保留文字，它的参与和变化移除。
pub fn drop_references(
    connection: &Connection,
    entity: &EntityRef,
    target: &EntityRef,
) -> rusqlite::Result<Option<ObjectEdit>> {
    edit_reversibly(connection, entity, |snapshot| {
        snapshot.links.retain(|link| link.target != *target);
        for document in snapshot.content.documents() {
            let rewritten = rewrite_mentions(document, |mentioned, label| {
                (mentioned != target).then(|| (mentioned.clone(), label.into()))
            });
            if let Some(rewritten) = rewritten {
                *document = rewritten;
            }
        }
        match &mut snapshot.content {
            ObjectContent::Event(_, participants, changes) => {
                participants.retain(|participant| {
                    participant.entity_type != target.entity_type
                        || participant.entity_id != target.entity_id
                });
                changes.retain(|change| change.entity != *target);
                for change in changes {
                    change.target.take_if(|linked| linked == target);
                }
            }
            ObjectContent::Axiom(rule) if target.entity_type == "event" => {
                rule.span.forget(&target.entity_id);
            }
            _ => {}
        }
    })
}

/// 对象之后又有修改时不动它，以免覆盖新写的内容。
pub fn revert_edit(connection: &Connection, edit: &ObjectEdit) -> rusqlite::Result<()> {
    let unchanged =
        capture(connection, &edit.entity)?.is_some_and(|(_, current, _)| current == edit.after);
    if unchanged {
        write_object(
            connection,
            Some(&edit.entity.entity_id),
            edit.before.clone(),
            VersionSource::Edit,
        )?;
    }
    Ok(())
}

/// 把一个字段改为引用，并记入来源对象的历史。
pub fn link_field(
    connection: &Connection,
    project_id: &str,
    link: &ObjectRef,
) -> rusqlite::Result<()> {
    keep_first_version(connection, &link.source)?;
    set_link(
        connection,
        project_id,
        &link.source,
        &link.field,
        Some(&link.target),
    )?;
    record(connection, project_id, &link.source, VersionSource::Edit)
}

pub fn restore_version(connection: &Connection, version_id: &str) -> rusqlite::Result<EntityRef> {
    let (entity, snapshot) = connection.query_row(
        "SELECT entity_type, entity_id, snapshot_json FROM object_versions WHERE id = ?1",
        [version_id],
        |row| {
            Ok((
                EntityRef {
                    entity_type: row.get(0)?,
                    entity_id: row.get(1)?,
                },
                decode_json::<ObjectSnapshot>(row.get(2)?, 2)?,
            ))
        },
    )?;
    write_object(
        connection,
        Some(&entity.entity_id),
        snapshot,
        VersionSource::Restore,
    )
}

/// 从新到旧。对象还没有改动过时为空。
pub fn list_versions(
    connection: &Connection,
    entity: &EntityRef,
) -> rusqlite::Result<Vec<ObjectVersion>> {
    let Some((_, current, _)) = capture(connection, entity)? else {
        return Ok(Vec::new());
    };
    let current = fields(connection, &current)?;
    let mut statement = connection.prepare(
        "SELECT id, created_at, source, snapshot_json FROM object_versions
         WHERE entity_type = ?1 AND entity_id = ?2 ORDER BY rowid",
    )?;
    let rows = statement
        .query_map(params![entity.entity_type, entity.entity_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                decode_json::<ObjectSnapshot>(row.get(3)?, 3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut previous: Option<Vec<Field>> = None;
    let mut versions = Vec::new();
    for (id, created_at, source, snapshot) in rows {
        let fields = fields(connection, &snapshot)?;
        versions.push(ObjectVersion {
            id,
            created_at,
            restored: source == VersionSource::Restore.slug(),
            changed: previous
                .as_ref()
                .map(|previous| {
                    differing(&fields, previous)
                        .map(|field| field.label)
                        .collect()
                })
                .unwrap_or_default(),
            differs: differing(&fields, &current)
                .map(|field| (field.label, field.text.clone()))
                .collect(),
        });
        previous = Some(fields);
    }
    versions.reverse();
    Ok(versions)
}

/// 版本从第一次修改开始记录，这时先存下修改前的内容。
fn keep_first_version(connection: &Connection, entity: &EntityRef) -> rusqlite::Result<()> {
    if latest(connection, entity)?.is_some() {
        return Ok(());
    }
    let Some((project_id, snapshot, updated_at)) = capture(connection, entity)? else {
        return Ok(());
    };
    insert(
        connection,
        &project_id,
        entity,
        &encode_json(&snapshot)?,
        VersionSource::Edit,
        &updated_at,
    )
}

fn record(
    connection: &Connection,
    project_id: &str,
    entity: &EntityRef,
    source: VersionSource,
) -> rusqlite::Result<()> {
    let Some((_, snapshot, _)) = capture(connection, entity)? else {
        return Ok(());
    };
    let json = encode_json(&snapshot)?;
    if let Some(latest) = latest(connection, entity)? {
        if latest.json == json {
            return Ok(());
        }
        let recent = latest.created_at > timestamp(OffsetDateTime::now_utc() - MERGE_WINDOW);
        // 内容少了一半以上多半是误删，另存一版，不覆盖刚写下的内容。
        let shrunk = json.len() * 2 < latest.json.len();
        let edits = source == VersionSource::Edit && latest.source == source.slug();
        if edits && recent && !shrunk && !latest.first {
            connection.execute(
                "UPDATE object_versions SET snapshot_json = ?2 WHERE id = ?1",
                params![latest.id, json],
            )?;
            return Ok(());
        }
    }
    insert(connection, project_id, entity, &json, source, &now())?;
    connection.execute(
        "DELETE FROM object_versions WHERE entity_type = ?1 AND entity_id = ?2 AND rowid NOT IN (
            SELECT rowid FROM object_versions WHERE entity_type = ?1 AND entity_id = ?2
            ORDER BY rowid DESC LIMIT ?3)",
        params![entity.entity_type, entity.entity_id, KEPT_VERSIONS],
    )?;
    Ok(())
}

fn insert(
    connection: &Connection,
    project_id: &str,
    entity: &EntityRef,
    json: &str,
    source: VersionSource,
    created_at: &str,
) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO object_versions
         (id, project_id, entity_type, entity_id, snapshot_json, source, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            new_id("version"),
            project_id,
            entity.entity_type,
            entity.entity_id,
            json,
            source.slug(),
            created_at
        ],
    )?;
    Ok(())
}

struct Latest {
    id: String,
    json: String,
    source: String,
    created_at: String,
    /// 唯一的一个版本是修改前的底稿，不能被合并覆盖。
    first: bool,
}

fn latest(connection: &Connection, entity: &EntityRef) -> rusqlite::Result<Option<Latest>> {
    connection
        .query_row(
            "SELECT id, snapshot_json, source, created_at,
                    (SELECT COUNT(*) FROM object_versions
                     WHERE entity_type = ?1 AND entity_id = ?2) = 1
             FROM object_versions WHERE entity_type = ?1 AND entity_id = ?2
             ORDER BY rowid DESC LIMIT 1",
            params![entity.entity_type, entity.entity_id],
            |row| {
                Ok(Latest {
                    id: row.get(0)?,
                    json: row.get(1)?,
                    source: row.get(2)?,
                    created_at: row.get(3)?,
                    first: row.get(4)?,
                })
            },
        )
        .optional()
}

/// 对象现在的内容，附带所属项目和最近修改时间。
fn capture(
    connection: &Connection,
    entity: &EntityRef,
) -> rusqlite::Result<Option<(String, ObjectSnapshot, String)>> {
    let id = &entity.entity_id;
    let found = match entity.entity_type.as_str() {
        "entry" => EntryRepository::new(connection).get(id)?.map(|item| {
            let draft = EntryDraft {
                project_id: item.project_id.clone(),
                entry_type: item.entry_type,
                title: item.title,
                summary: item.summary,
                body: item.body,
                tags: item.tags,
                status: item.status,
            };
            (
                item.project_id,
                ObjectContent::Entry(draft),
                item.updated_at,
            )
        }),
        "character" => CharacterRepository::new(connection).get(id)?.map(|item| {
            let draft = CharacterDraft {
                project_id: item.project_id.clone(),
                name: item.name,
                aliases: item.aliases,
                summary: item.summary,
                appearance: item.appearance,
                goals: item.goals,
                motivations: item.motivations,
                fears: item.fears,
                voice: item.voice,
                faction: item.faction,
                tags: item.tags,
            };
            (
                item.project_id,
                ObjectContent::Character(draft),
                item.updated_at,
            )
        }),
        "event" => {
            let events = EventRepository::new(connection);
            match events.get(id)? {
                Some(item) => {
                    let participants = events
                        .list_participants(id)?
                        .into_iter()
                        .map(|participant| EventParticipantDraft {
                            entity_type: participant.entity_type,
                            entity_id: participant.entity_id,
                            role: participant.role,
                        })
                        .collect();
                    let draft = EventDraft {
                        project_id: item.project_id.clone(),
                        title: item.title,
                        description: item.description,
                        time_label: item.time_label,
                        sort_key: item.sort_key,
                        undated: item.undated,
                        start_label: item.start_label,
                        end_label: item.end_label,
                        location: item.location,
                        importance: item.importance,
                        outcome: item.outcome,
                        tags: item.tags,
                    };
                    Some((
                        item.project_id,
                        ObjectContent::Event(
                            draft,
                            participants,
                            StateChangeRepository::new(connection).list_event(id)?,
                        ),
                        item.updated_at,
                    ))
                }
                None => None,
            }
        }
        "axiom" => AxiomRepository::new(connection).get(id)?.map(|item| {
            let draft = AxiomDraft {
                project_id: item.project_id.clone(),
                subject: item.subject,
                predicate: item.predicate,
                object: item.object,
                scope_time: item.scope_time,
                scope_location: item.scope_location,
                span: item.span,
                certainty: item.certainty,
                source_entity_type: item.source_entity_type,
                source_entity_id: item.source_entity_id,
                natural_language: item.natural_language,
                tags: item.tags,
            };
            (
                item.project_id,
                ObjectContent::Axiom(draft),
                item.updated_at,
            )
        }),
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let Some((project_id, content, updated_at)) = found else {
        return Ok(None);
    };
    let links = ObjectRefRepository::new(connection)
        .list_source(entity)?
        .into_iter()
        .filter(|reference| reference.field != MENTION_FIELD)
        .map(|reference| FieldLink {
            field: reference.field,
            target: reference.target,
        })
        .collect();
    Ok(Some((
        project_id,
        ObjectSnapshot { content, links },
        updated_at,
    )))
}

impl ObjectContent {
    /// 能写 `@` 引用的长文字，与 `text_columns` 一致。
    fn documents(&mut self) -> Vec<&mut String> {
        match self {
            Self::Entry(item) => vec![&mut item.summary, &mut item.body],
            Self::Character(item) => vec![
                &mut item.summary,
                &mut item.appearance,
                &mut item.goals,
                &mut item.motivations,
                &mut item.fears,
                &mut item.voice,
            ],
            Self::Event(item, ..) => vec![&mut item.description, &mut item.outcome],
            Self::Axiom(item) => vec![&mut item.natural_language],
        }
    }

    fn entity(&self, id: &str) -> EntityRef {
        let entity_type = match self {
            Self::Entry(_) => "entry",
            Self::Character(_) => "character",
            Self::Event(..) => "event",
            Self::Axiom(_) => "axiom",
        };
        EntityRef {
            entity_type: entity_type.into(),
            entity_id: id.into(),
        }
    }

    fn write(
        self,
        connection: &Connection,
        id: Option<&str>,
    ) -> rusqlite::Result<(String, EntityRef)> {
        macro_rules! save {
            ($repository:ident, $($draft:expr),+) => {{
                let repository = $repository::new(connection);
                let saved = match id {
                    Some(id) => repository.update(id, $($draft),+),
                    None => repository.create($($draft),+),
                }?;
                (saved.project_id, saved.id)
            }};
        }
        let kind = self.entity("");
        let (project_id, entity_id) = match self {
            Self::Entry(draft) => save!(EntryRepository, draft),
            Self::Character(draft) => save!(CharacterRepository, draft),
            Self::Event(draft, participants, changes) => {
                let saved = save!(EventRepository, draft, participants);
                StateChangeRepository::new(connection).replace(&saved.0, &saved.1, &changes)?;
                saved
            }
            Self::Axiom(draft) => save!(AxiomRepository, draft),
        };
        Ok((project_id, EntityRef { entity_id, ..kind }))
    }
}

struct Field {
    label: &'static str,
    /// 用于比较；格式变化也算改动。
    raw: String,
    text: String,
}

fn differing<'a>(fields: &'a [Field], other: &'a [Field]) -> impl Iterator<Item = &'a Field> {
    fields
        .iter()
        .zip(other)
        .filter(|(field, other)| field.raw != other.raw)
        .map(|(field, _)| field)
}

/// 同一类对象的字段数量和顺序固定，因此可以逐项比较。
fn fields(connection: &Connection, snapshot: &ObjectSnapshot) -> rusqlite::Result<Vec<Field>> {
    let plain = |label, text: &str| Field {
        label,
        raw: text.into(),
        text: text.into(),
    };
    let rich = |label, document: &str| Field {
        label,
        raw: document.into(),
        text: entry_rich_text_to_plain_text(document),
    };
    let list = |label, items: &[String]| plain(label, &items.join("、"));
    let mut fields = match &snapshot.content {
        ObjectContent::Entry(item) => vec![
            plain("标题", &item.title),
            plain("类型", &item.entry_type),
            Field {
                text: match item.status.as_str() {
                    "draft" => "草稿".into(),
                    "ready" => "定稿".into(),
                    other => other.into(),
                },
                ..plain("状态", &item.status)
            },
            list("标签", &item.tags),
            rich("摘要", &item.summary),
            rich("正文", &item.body),
        ],
        ObjectContent::Character(item) => vec![
            plain("姓名", &item.name),
            plain("阵营", &item.faction),
            list("别名", &item.aliases),
            list("标签", &item.tags),
            rich("简介", &item.summary),
            rich("动机", &item.motivations),
            rich("目标", &item.goals),
            rich("恐惧", &item.fears),
            rich("外貌", &item.appearance),
            rich("语气", &item.voice),
        ],
        ObjectContent::Event(item, participants, changes) => {
            let mut names = Vec::new();
            for participant in participants {
                let title = load_entity_title(
                    connection,
                    &participant.entity_type,
                    &participant.entity_id,
                )?
                .unwrap_or_else(|| "已删除的对象".into());
                names.push(if participant.role.is_empty() {
                    title
                } else {
                    format!("{title}（{}）", participant.role)
                });
            }
            vec![
                plain("标题", &item.title),
                plain("时间", &item.time_label),
                plain("地点", &item.location),
                plain("开始", &item.start_label),
                plain("结束", &item.end_label),
                Field {
                    text: if item.undated {
                        "还没排时间".into()
                    } else {
                        item.sort_key.to_string()
                    },
                    ..plain("先后", &format!("{} {}", item.undated, item.sort_key))
                },
                plain("重要度", &item.importance.to_string()),
                list("标签", &item.tags),
                Field {
                    label: "参与者",
                    raw: encode_json(participants)?,
                    text: names.join("、"),
                },
                rich("经过", &item.description),
                rich("结果", &item.outcome),
                Field {
                    label: "变化",
                    raw: encode_json(changes)?,
                    text: changes
                        .iter()
                        .map(|change| {
                            let entity = &change.entity;
                            let name = load_entity_title(
                                connection,
                                &entity.entity_type,
                                &entity.entity_id,
                            )?
                            .unwrap_or_else(|| "已删除的对象".into());
                            Ok(describe(change, &name))
                        })
                        .collect::<rusqlite::Result<Vec<_>>>()?
                        .join("\n"),
                },
            ]
        }
        ObjectContent::Axiom(item) => vec![
            plain("主语", &item.subject),
            plain("谓语", &item.predicate),
            plain("宾语", &item.object),
            rich("说明", &item.natural_language),
            plain("适用时间", &item.scope_time),
            Field {
                raw: encode_json(&item.span)?,
                ..plain("起止事件", &span_text(connection, &item.span)?)
            },
            plain("适用地点", &item.scope_location),
            plain(
                "确定度",
                if is_rumor(item.certainty) {
                    "传闻"
                } else {
                    "确定"
                },
            ),
            list("标签", &item.tags),
        ],
    };
    let mut links = Vec::new();
    for link in &snapshot.links {
        let target = &link.target;
        links.extend(load_entity_title(
            connection,
            &target.entity_type,
            &target.entity_id,
        )?);
    }
    fields.push(Field {
        label: "引用",
        raw: encode_json(&snapshot.links)?,
        text: links.join("、"),
    });
    Ok(fields)
}

/// “从「甲」开始，到「乙」为止”；不限时为空。
fn span_text(connection: &Connection, span: &EventSpan) -> rusqlite::Result<String> {
    let mut parts = Vec::new();
    for (id, before, after) in [
        (&span.start_event_id, "从", "开始"),
        (&span.end_event_id, "到", "为止"),
    ] {
        if let Some(id) = id {
            let title = load_entity_title(connection, "event", id)?
                .unwrap_or_else(|| "已删除的事件".into());
            parts.push(format!("{before}「{title}」{after}"));
        }
    }
    Ok(parts.join("，"))
}
