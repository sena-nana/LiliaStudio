use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::shared::{new_id, now};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct EntityRef {
    pub entity_type: String,
    pub entity_id: String,
}

impl EntityRef {
    pub fn entry(entity_id: String) -> Self {
        Self {
            entity_type: "entry".into(),
            entity_id,
        }
    }
}

/// 从哪个事件开始，到哪个事件为止；空表示不限。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct EventSpan {
    pub start_event_id: Option<String>,
    pub end_event_id: Option<String>,
}

impl EventSpan {
    pub fn is_open(&self) -> bool {
        self.start_event_id.is_none() && self.end_event_id.is_none()
    }

    pub fn mentions(&self, event_id: &str) -> bool {
        [&self.start_event_id, &self.end_event_id]
            .into_iter()
            .any(|id| id.as_deref() == Some(event_id))
    }

    pub(crate) fn forget(&mut self, event_id: &str) {
        for id in [&mut self.start_event_id, &mut self.end_event_id] {
            if id.as_deref() == Some(event_id) {
                *id = None;
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Relation {
    pub id: String,
    pub project_id: String,
    pub source: EntityRef,
    pub target: EntityRef,
    pub relation_type: String,
    pub description: String,
    pub confidence: f64,
    pub directed: bool,
    #[serde(flatten)]
    pub span: EventSpan,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RelationDraft {
    pub project_id: String,
    pub source: EntityRef,
    pub target: EntityRef,
    pub relation_type: String,
    pub description: String,
    pub confidence: f64,
    pub directed: bool,
    #[serde(flatten)]
    pub span: EventSpan,
}

pub struct RelationRepository<'a> {
    connection: &'a Connection,
}

impl<'a> RelationRepository<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    pub fn create(&self, draft: RelationDraft) -> rusqlite::Result<Relation> {
        let id = new_id("relation");
        let timestamp = now();
        self.connection.execute(
            "INSERT INTO relations
             (id, project_id, source_type, source_id, target_type, target_id, relation_type,
              description, confidence, directed, start_event_id, end_event_id,
              created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)",
            params![
                id,
                draft.project_id,
                draft.source.entity_type,
                draft.source.entity_id,
                draft.target.entity_type,
                draft.target.entity_id,
                draft.relation_type,
                draft.description,
                draft.confidence,
                draft.directed as i64,
                draft.span.start_event_id,
                draft.span.end_event_id,
                timestamp
            ],
        )?;
        self.get(&id)
            .map(|relation| relation.expect("created relation should exist"))
    }

    pub fn update(&self, id: &str, draft: RelationDraft) -> rusqlite::Result<Relation> {
        self.connection.execute(
            "UPDATE relations
             SET source_type = ?2, source_id = ?3, target_type = ?4, target_id = ?5,
                 relation_type = ?6, description = ?7, confidence = ?8,
                 directed = ?9, start_event_id = ?10, end_event_id = ?11,
                 updated_at = ?12
             WHERE id = ?1",
            params![
                id,
                draft.source.entity_type,
                draft.source.entity_id,
                draft.target.entity_type,
                draft.target.entity_id,
                draft.relation_type,
                draft.description,
                draft.confidence,
                draft.directed as i64,
                draft.span.start_event_id,
                draft.span.end_event_id,
                now()
            ],
        )?;
        self.get(id)
            .map(|relation| relation.expect("updated relation should exist"))
    }

    pub fn soft_delete(&self, id: &str) -> rusqlite::Result<()> {
        let timestamp = now();
        self.connection.execute(
            "UPDATE relations SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![id, timestamp],
        )?;
        Ok(())
    }

    pub fn restore(&self, id: &str) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE relations SET deleted_at = NULL, updated_at = ?2 WHERE id = ?1",
            params![id, now()],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> rusqlite::Result<Option<Relation>> {
        let mut statement = self.connection.prepare(
            "SELECT id, project_id, source_type, source_id, target_type, target_id, relation_type,
                    description, confidence, directed, created_at, updated_at, deleted_at,
                    start_event_id, end_event_id
             FROM relations WHERE id = ?1",
        )?;
        let mut rows = statement.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(map_relation(row)?))
        } else {
            Ok(None)
        }
    }

    pub fn list_backlinks(&self, target: &EntityRef) -> rusqlite::Result<Vec<Relation>> {
        let mut statement = self.connection.prepare(
            "SELECT id, project_id, source_type, source_id, target_type, target_id, relation_type,
                    description, confidence, directed, created_at, updated_at, deleted_at,
                    start_event_id, end_event_id
             FROM relations
             WHERE target_type = ?1 AND target_id = ?2 AND deleted_at IS NULL
             ORDER BY updated_at DESC",
        )?;
        let relations = statement
            .query_map(params![target.entity_type, target.entity_id], map_relation)?
            .collect();
        relations
    }

    /// 任意一端是这个对象的关系。
    pub fn list_linked(&self, entity: &EntityRef) -> rusqlite::Result<Vec<Relation>> {
        let mut statement = self.connection.prepare(
            "SELECT id, project_id, source_type, source_id, target_type, target_id, relation_type,
                    description, confidence, directed, created_at, updated_at, deleted_at,
                    start_event_id, end_event_id
             FROM relations
             WHERE deleted_at IS NULL
               AND ((source_type = ?1 AND source_id = ?2) OR (target_type = ?1 AND target_id = ?2))",
        )?;
        let relations = statement
            .query_map(params![entity.entity_type, entity.entity_id], map_relation)?
            .collect();
        relations
    }

    /// 从这个事件开始或到它为止的关系。
    pub fn list_bounded(&self, event_id: &str) -> rusqlite::Result<Vec<Relation>> {
        let mut statement = self.connection.prepare(
            "SELECT id, project_id, source_type, source_id, target_type, target_id, relation_type,
                    description, confidence, directed, created_at, updated_at, deleted_at,
                    start_event_id, end_event_id
             FROM relations
             WHERE deleted_at IS NULL AND (start_event_id = ?1 OR end_event_id = ?1)",
        )?;
        let relations = statement.query_map([event_id], map_relation)?.collect();
        relations
    }

    pub fn set_span(&self, id: &str, span: &EventSpan) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE relations SET start_event_id = ?2, end_event_id = ?3, updated_at = ?4
             WHERE id = ?1",
            params![id, span.start_event_id, span.end_event_id, now()],
        )?;
        Ok(())
    }

    pub fn list_project(&self, project_id: &str) -> rusqlite::Result<Vec<Relation>> {
        let mut statement = self.connection.prepare(
            "SELECT id, project_id, source_type, source_id, target_type, target_id, relation_type,
                    description, confidence, directed, created_at, updated_at, deleted_at,
                    start_event_id, end_event_id
             FROM relations
             WHERE project_id = ?1 AND deleted_at IS NULL
             ORDER BY updated_at DESC",
        )?;
        let relations = statement
            .query_map(params![project_id], map_relation)?
            .collect();
        relations
    }
}

fn map_relation(row: &rusqlite::Row<'_>) -> rusqlite::Result<Relation> {
    Ok(Relation {
        id: row.get(0)?,
        project_id: row.get(1)?,
        source: EntityRef {
            entity_type: row.get(2)?,
            entity_id: row.get(3)?,
        },
        target: EntityRef {
            entity_type: row.get(4)?,
            entity_id: row.get(5)?,
        },
        relation_type: row.get(6)?,
        description: row.get(7)?,
        confidence: row.get(8)?,
        directed: row.get::<_, i64>(9)? != 0,
        span: EventSpan {
            start_event_id: row.get(13)?,
            end_event_id: row.get(14)?,
        },
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        deleted_at: row.get(12)?,
    })
}
