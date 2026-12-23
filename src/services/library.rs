use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::domain::{
    axiom::{Axiom, AxiomRepository},
    character::{Character, CharacterRepository},
    entry::{Entry, EntryRepository},
    event::{Event, EventParticipant, EventRepository},
    object_ref::{ObjectRef, ObjectRefRepository},
    relation::{Relation, RelationRepository},
};
use crate::services::character_growth::{list_growth_workspace, CharacterGrowthWorkspaceSnapshot};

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
        growth: list_growth_workspace(connection, project_id)?,
    })
}
