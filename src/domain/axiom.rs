use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::{
    relation::EventSpan,
    shared::{decode_json, encode_json, new_id, now},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Axiom {
    pub id: String,
    pub project_id: String,
    pub subject: String,
    pub predicate: String,
    pub object: String,
    pub scope_time: String,
    pub scope_location: String,
    #[serde(flatten)]
    pub span: EventSpan,
    pub certainty: f64,
    pub source_entity_type: Option<String>,
    pub source_entity_id: Option<String>,
    pub natural_language: String,
    pub tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AxiomDraft {
    pub project_id: String,
    pub subject: String,
    pub predicate: String,
    pub object: String,
    pub scope_time: String,
    pub scope_location: String,
    #[serde(flatten)]
    pub span: EventSpan,
    pub certainty: f64,
    pub source_entity_type: Option<String>,
    pub source_entity_id: Option<String>,
    pub natural_language: String,
    pub tags: Vec<String>,
}

/// 改为传闻时写入的确定度；已经低于 1 的保留原值。
pub const RUMOR: f64 = 0.5;

/// 确定度等于 1 为确定，小于 1 为传闻。
pub fn is_rumor(certainty: f64) -> bool {
    certainty < 1.0
}

pub struct AxiomRepository<'a> {
    connection: &'a Connection,
}

impl<'a> AxiomRepository<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    pub fn create(&self, draft: AxiomDraft) -> rusqlite::Result<Axiom> {
        let id = new_id("axiom");
        let timestamp = now();
        let tags = encode_json(&draft.tags)?;
        self.connection.execute(
            "INSERT INTO axioms
             (id, project_id, subject, predicate, object, scope_time, scope_location, certainty,
              source_entity_type, source_entity_id, natural_language, tags_json, start_event_id, end_event_id,
              created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15)",
            params![
                id,
                draft.project_id,
                draft.subject,
                draft.predicate,
                draft.object,
                draft.scope_time,
                draft.scope_location,
                draft.certainty,
                draft.source_entity_type,
                draft.source_entity_id,
                draft.natural_language,
                tags,
                draft.span.start_event_id,
                draft.span.end_event_id,
                timestamp
            ],
        )?;
        self.get(&id)
            .map(|axiom| axiom.expect("created axiom should exist"))
    }

    pub fn update(&self, id: &str, draft: AxiomDraft) -> rusqlite::Result<Axiom> {
        let tags = encode_json(&draft.tags)?;
        self.connection.execute(
            "UPDATE axioms
             SET subject = ?2, predicate = ?3, object = ?4, scope_time = ?5,
                 scope_location = ?6, certainty = ?7, source_entity_type = ?8,
                 source_entity_id = ?9, natural_language = ?10, tags_json = ?11,
                 start_event_id = ?12, end_event_id = ?13, updated_at = ?14
             WHERE id = ?1",
            params![
                id,
                draft.subject,
                draft.predicate,
                draft.object,
                draft.scope_time,
                draft.scope_location,
                draft.certainty,
                draft.source_entity_type,
                draft.source_entity_id,
                draft.natural_language,
                tags,
                draft.span.start_event_id,
                draft.span.end_event_id,
                now()
            ],
        )?;
        self.get(id)
            .map(|axiom| axiom.expect("updated axiom should exist"))
    }

    pub fn soft_delete(&self, id: &str) -> rusqlite::Result<()> {
        let timestamp = now();
        self.connection.execute(
            "UPDATE axioms SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![id, timestamp],
        )?;
        Ok(())
    }

    pub fn restore(&self, id: &str) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE axioms SET deleted_at = NULL, updated_at = ?2 WHERE id = ?1",
            params![id, now()],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> rusqlite::Result<Option<Axiom>> {
        self.connection
            .query_row(
                "SELECT id, project_id, subject, predicate, object, scope_time, scope_location,
                        certainty, source_entity_type, source_entity_id, natural_language,
                        tags_json, created_at, updated_at, deleted_at,
                        start_event_id, end_event_id
                 FROM axioms WHERE id = ?1",
                params![id],
                map_axiom,
            )
            .optional()
    }

    pub fn search(&self, project_id: &str, query: &str) -> rusqlite::Result<Vec<Axiom>> {
        let like_query = format!("%{query}%");
        let mut statement = self.connection.prepare(
            "SELECT id, project_id, subject, predicate, object, scope_time, scope_location,
                    certainty, source_entity_type, source_entity_id, natural_language,
                    tags_json, created_at, updated_at, deleted_at,
                    start_event_id, end_event_id
             FROM axioms
             WHERE project_id = ?1
               AND deleted_at IS NULL
               AND (subject LIKE ?2 OR predicate LIKE ?2 OR object LIKE ?2 OR natural_language LIKE ?2)
             ORDER BY updated_at DESC",
        )?;
        let axioms = statement
            .query_map(params![project_id, like_query], map_axiom)?
            .collect();
        axioms
    }

    pub fn list_active(&self, project_id: &str) -> rusqlite::Result<Vec<Axiom>> {
        self.search(project_id, "")
    }
}

fn map_axiom(row: &rusqlite::Row<'_>) -> rusqlite::Result<Axiom> {
    Ok(Axiom {
        id: row.get(0)?,
        project_id: row.get(1)?,
        subject: row.get(2)?,
        predicate: row.get(3)?,
        object: row.get(4)?,
        scope_time: row.get(5)?,
        scope_location: row.get(6)?,
        span: EventSpan {
            start_event_id: row.get(15)?,
            end_event_id: row.get(16)?,
        },
        certainty: row.get(7)?,
        source_entity_type: row.get(8)?,
        source_entity_id: row.get(9)?,
        natural_language: row.get(10)?,
        tags: decode_json(row.get(11)?, 11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
        deleted_at: row.get(14)?,
    })
}
