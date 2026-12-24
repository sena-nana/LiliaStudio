use std::collections::HashMap;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::domain::{
    axiom::{Axiom, AxiomDraft, AxiomRepository},
    character::{Character, CharacterDraft, CharacterRepository},
    character_trait_delta::{
        CharacterTraitDeltaRecord, CharacterTraitDeltaRecordDraft, CharacterTraitDeltaRepository,
    },
    check_waiver::{CheckWaiver, CheckWaiverRepository},
    entry::{Entry, EntryDraft, EntryRepository},
    entry_rich_text::normalize_entry_rich_text,
    event::{Event, EventDraft, EventParticipant, EventParticipantDraft, EventRepository},
    object_ref::{ObjectRef, ObjectRefRepository, MENTION_FIELD},
    project::{Project, ProjectDraft, ProjectRepository},
    relation::{EntityRef, Relation, RelationDraft, RelationRepository},
};
use crate::services::{
    audit::{audit_snapshot, remap_key},
    character_growth::list_growth_workspace,
    library::load_project_snapshot,
    references::{rewrite_documents, set_link, sync_mentions},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectArchive {
    pub version: u32,
    pub project: Project,
    pub entries: Vec<Entry>,
    pub characters: Vec<Character>,
    pub events: Vec<Event>,
    pub axioms: Vec<Axiom>,
    pub relations: Vec<Relation>,
    /// 版本 3 新增；版本 2 的归档没有这两组数据。
    #[serde(default)]
    pub participants: Vec<EventParticipant>,
    #[serde(default)]
    pub trait_deltas: Vec<CharacterTraitDeltaRecord>,
    /// 字段引用；正文引用随正文保存，不重复写出。
    #[serde(default)]
    pub links: Vec<ObjectRef>,
    /// 版本 4 新增：有意保留的检查问题。
    #[serde(default)]
    pub waivers: Vec<ArchivedWaiver>,
}

/// 指纹取决于内容，导入后重新计算。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedWaiver {
    pub issue_key: String,
    pub reason: String,
}

pub const ARCHIVE_VERSION: u32 = 4;

impl ProjectArchive {
    pub fn parse(json: &str) -> Result<Self, String> {
        let archive: Self =
            serde_json::from_str(json).map_err(|error| format!("不是有效的项目归档：{error}"))?;
        if archive.version > ARCHIVE_VERSION {
            return Err(format!(
                "归档版本 {} 高于当前支持的版本 {ARCHIVE_VERSION}，请升级 Ameya 后再导入",
                archive.version
            ));
        }
        Ok(archive)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportedProject {
    pub project: Project,
}

pub fn export_project(
    connection: &Connection,
    project_id: &str,
) -> rusqlite::Result<ProjectArchive> {
    let project = ProjectRepository::new(connection)
        .get(project_id)?
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    Ok(ProjectArchive {
        version: ARCHIVE_VERSION,
        entries: EntryRepository::new(connection).list_active(project_id)?,
        characters: CharacterRepository::new(connection).list_active(project_id)?,
        events: EventRepository::new(connection).list_active(project_id)?,
        axioms: AxiomRepository::new(connection).list_active(project_id)?,
        relations: RelationRepository::new(connection).list_project(project_id)?,
        participants: EventRepository::new(connection).list_project_participants(project_id)?,
        trait_deltas: list_growth_workspace(connection, project_id)?.records,
        links: ObjectRefRepository::new(connection)
            .list_project(project_id)?
            .into_iter()
            .filter(|reference| reference.field != MENTION_FIELD)
            .collect(),
        waivers: audit_snapshot(&load_project_snapshot(connection, project_id)?)
            .into_iter()
            .filter_map(|issue| {
                Some(ArchivedWaiver {
                    issue_key: issue.key,
                    reason: issue.kept?,
                })
            })
            .collect(),
        project,
    })
}

/// 逐表写入新项目并重映射 ID；调用方负责把整个过程放进一个事务。
pub fn import_project(
    connection: &Connection,
    archive: ProjectArchive,
) -> rusqlite::Result<ImportedProject> {
    let project = ProjectRepository::new(connection).create_with_name_suffix(
        ProjectDraft {
            name: archive.project.name,
            description: archive.project.description,
        },
        " 副本",
    )?;

    let entries = EntryRepository::new(connection);
    let mut id_map = HashMap::new();
    for entry in archive.entries {
        let old_id = entry.id;
        let created = entries.create(EntryDraft {
            project_id: project.id.clone(),
            entry_type: entry.entry_type,
            title: entry.title,
            summary: normalize_entry_rich_text(&entry.summary),
            body: normalize_entry_rich_text(&entry.body),
            tags: entry.tags,
            status: entry.status,
        })?;
        id_map.insert(entity_key("entry", &old_id), created.id);
    }

    let characters = CharacterRepository::new(connection);
    for character in archive.characters {
        let old_id = character.id;
        let created = characters.create(CharacterDraft {
            project_id: project.id.clone(),
            name: character.name,
            aliases: character.aliases,
            summary: character.summary,
            appearance: character.appearance,
            goals: character.goals,
            motivations: character.motivations,
            fears: character.fears,
            faction: character.faction,
            tags: character.tags,
        })?;
        id_map.insert(entity_key("character", &old_id), created.id);
    }

    let events = EventRepository::new(connection);
    for event in archive.events {
        let old_id = event.id;
        let created = events.create(
            EventDraft {
                project_id: project.id.clone(),
                title: event.title,
                description: event.description,
                time_label: event.time_label,
                sort_key: event.sort_key,
                start_label: event.start_label,
                end_label: event.end_label,
                location: event.location,
                importance: event.importance,
                outcome: event.outcome,
                tags: event.tags,
            },
            vec![],
        )?;
        id_map.insert(entity_key("event", &old_id), created.id);
    }

    let mut participants: HashMap<String, Vec<EventParticipantDraft>> = HashMap::new();
    for participant in archive.participants {
        let (Some(event_id), Some(entity_id)) = (
            id_map.get(&entity_key("event", &participant.event_id)),
            id_map.get(&entity_key(
                &participant.entity_type,
                &participant.entity_id,
            )),
        ) else {
            continue;
        };
        participants
            .entry(event_id.clone())
            .or_default()
            .push(EventParticipantDraft {
                entity_type: participant.entity_type,
                entity_id: entity_id.clone(),
                role: participant.role,
            });
    }
    for (event_id, participants) in participants {
        events.replace_participants(&event_id, participants)?;
    }

    let trait_deltas = CharacterTraitDeltaRepository::new(connection);
    for record in archive.trait_deltas {
        let (Some(character_id), Some(source_event_id)) = (
            id_map.get(&entity_key("character", &record.character_id)),
            id_map.get(&entity_key("event", &record.source_event_id)),
        ) else {
            continue;
        };
        trait_deltas.create(CharacterTraitDeltaRecordDraft {
            project_id: project.id.clone(),
            character_id: character_id.clone(),
            source_event_id: source_event_id.clone(),
            trait_name: record.trait_name,
            delta: record.delta,
            reason: record.reason,
        })?;
    }

    let axioms = AxiomRepository::new(connection);
    for axiom in archive.axioms {
        let old_id = axiom.id;
        let source = axiom
            .source_entity_type
            .zip(axiom.source_entity_id)
            .and_then(|(entity_type, entity_id)| {
                remap_entity_ref(
                    EntityRef {
                        entity_type,
                        entity_id,
                    },
                    &id_map,
                )
            });
        let (source_entity_type, source_entity_id) = source
            .map(|source| (source.entity_type, source.entity_id))
            .unzip();
        let created = axioms.create(AxiomDraft {
            project_id: project.id.clone(),
            subject: axiom.subject,
            predicate: axiom.predicate,
            object: axiom.object,
            scope_time: axiom.scope_time,
            scope_location: axiom.scope_location,
            certainty: axiom.certainty,
            source_entity_type,
            source_entity_id,
            natural_language: axiom.natural_language,
            tags: axiom.tags,
        })?;
        id_map.insert(entity_key("axiom", &old_id), created.id);
    }

    for (key, id) in &id_map {
        let Some((entity_type, _)) = key.split_once(':') else {
            continue;
        };
        let source = EntityRef {
            entity_type: entity_type.into(),
            entity_id: id.clone(),
        };
        // 归档里没有的对象不能再引用，保留名称作为普通文字。
        rewrite_documents(connection, &source, |target, label| {
            Ok(remap_entity_ref(target.clone(), &id_map).map(|target| (target, label.into())))
        })?;
        sync_mentions(connection, &source)?;
    }

    for link in archive.links {
        let (Some(source), Some(target)) = (
            remap_entity_ref(link.source, &id_map),
            remap_entity_ref(link.target, &id_map),
        ) else {
            continue;
        };
        set_link(connection, &project.id, &source, &link.field, Some(&target))?;
    }

    let relations = RelationRepository::new(connection);
    for relation in archive.relations {
        // 归档可能包含指向已删除对象的关系，新项目里没有对应对象。
        let (Some(source), Some(target)) = (
            remap_entity_ref(relation.source, &id_map),
            remap_entity_ref(relation.target, &id_map),
        ) else {
            continue;
        };
        relations.create(RelationDraft {
            project_id: project.id.clone(),
            source,
            target,
            relation_type: relation.relation_type,
            description: relation.description,
            confidence: relation.confidence,
            directed: relation.directed,
        })?;
    }

    if !archive.waivers.is_empty() {
        let ids: HashMap<_, _> = id_map
            .iter()
            .filter_map(|(key, id)| Some((key.split_once(':')?.1, id.clone())))
            .collect();
        let issues = audit_snapshot(&load_project_snapshot(connection, &project.id)?);
        let waivers = CheckWaiverRepository::new(connection);
        for waiver in archive.waivers {
            let Some(key) = remap_key(&waiver.issue_key, |id| ids.get(id).cloned()) else {
                continue;
            };
            let fingerprint = issues
                .iter()
                .find(|issue| issue.key == key)
                .and_then(|issue| issue.fingerprint.clone());
            if let Some(fingerprint) = fingerprint {
                waivers.save(
                    &project.id,
                    &CheckWaiver {
                        issue_key: key,
                        fingerprint,
                        reason: waiver.reason,
                    },
                )?;
            }
        }
    }

    Ok(ImportedProject { project })
}

fn remap_entity_ref(entity_ref: EntityRef, id_map: &HashMap<String, String>) -> Option<EntityRef> {
    let entity_id = id_map
        .get(&entity_key(&entity_ref.entity_type, &entity_ref.entity_id))?
        .clone();
    Some(EntityRef {
        entity_type: entity_ref.entity_type,
        entity_id,
    })
}

fn entity_key(entity_type: &str, entity_id: &str) -> String {
    format!("{entity_type}:{entity_id}")
}
