use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::domain::{
    axiom::{Axiom, AxiomRepository},
    character::{Character, CharacterRepository},
    check_waiver::{CheckWaiver, CheckWaiverRepository},
    entry::{Entry, EntryRepository},
    event::{Event, EventParticipant, EventRepository},
    object_ref::{ObjectRef, ObjectRefRepository},
    relation::{EntityRef, Relation, RelationRepository},
};
use crate::services::character_growth::{list_growth_workspace, CharacterGrowthWorkspaceSnapshot};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeletedObject {
    pub entity: EntityRef,
    pub title: String,
    pub deleted_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryProjectSnapshot {
    pub project_id: String,
    pub entries: Vec<Entry>,
    pub characters: Vec<Character>,
    pub events: Vec<Event>,
    pub participants: Vec<EventParticipant>,
    pub axioms: Vec<Axiom>,
    pub relations: Vec<Relation>,
    pub references: Vec<ObjectRef>,
    pub deleted: Vec<DeletedObject>,
    pub waivers: Vec<CheckWaiver>,
    pub growth: CharacterGrowthWorkspaceSnapshot,
}

pub fn load_project_snapshot(
    connection: &Connection,
    project_id: &str,
) -> rusqlite::Result<LibraryProjectSnapshot> {
    Ok(LibraryProjectSnapshot {
        project_id: project_id.to_string(),
        entries: EntryRepository::new(connection).list_active(project_id)?,
        characters: CharacterRepository::new(connection).list_active(project_id)?,
        events: EventRepository::new(connection).list_active(project_id)?,
        participants: EventRepository::new(connection).list_project_participants(project_id)?,
        axioms: AxiomRepository::new(connection).list_active(project_id)?,
        relations: RelationRepository::new(connection).list_project(project_id)?,
        references: ObjectRefRepository::new(connection).list_project(project_id)?,
        deleted: list_deleted(connection, project_id)?,
        waivers: CheckWaiverRepository::new(connection).list_project(project_id)?,
        growth: list_growth_workspace(connection, project_id)?,
    })
}

/// 从最近删除的开始。
pub fn list_deleted(
    connection: &Connection,
    project_id: &str,
) -> rusqlite::Result<Vec<DeletedObject>> {
    let mut statement = connection.prepare(
        "SELECT 'entry', id, title, deleted_at FROM entries
         WHERE project_id = ?1 AND deleted_at IS NOT NULL
         UNION ALL
         SELECT 'character', id, name, deleted_at FROM characters
         WHERE project_id = ?1 AND deleted_at IS NOT NULL
         UNION ALL
         SELECT 'event', id, title, deleted_at FROM events
         WHERE project_id = ?1 AND deleted_at IS NOT NULL
         UNION ALL
         SELECT 'axiom', id, subject, deleted_at FROM axioms
         WHERE project_id = ?1 AND deleted_at IS NOT NULL
         ORDER BY 4 DESC",
    )?;
    let objects = statement
        .query_map([project_id], |row| {
            Ok(DeletedObject {
                entity: EntityRef {
                    entity_type: row.get(0)?,
                    entity_id: row.get(1)?,
                },
                title: row.get(2)?,
                deleted_at: row.get(3)?,
            })
        })?
        .collect();
    objects
}
