use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::relation::EntityRef;

/// 正文里的 `@` 引用；这类行由正文派生，不单独编辑。
pub const MENTION_FIELD: &str = "mention";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct ObjectRef {
    pub source: EntityRef,
    pub field: String,
    pub target: EntityRef,
}

pub struct ObjectRefRepository<'a> {
    connection: &'a Connection,
}

impl<'a> ObjectRefRepository<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    pub fn replace(
        &self,
        project_id: &str,
        source: &EntityRef,
        field: &str,
        targets: &[EntityRef],
    ) -> rusqlite::Result<()> {
        self.connection.execute(
            "DELETE FROM object_refs WHERE source_type = ?1 AND source_id = ?2 AND field = ?3",
            params![source.entity_type, source.entity_id, field],
        )?;
        for target in targets {
            self.connection.execute(
                "INSERT OR IGNORE INTO object_refs
                 (project_id, source_type, source_id, field, target_type, target_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    project_id,
                    source.entity_type,
                    source.entity_id,
                    field,
                    target.entity_type,
                    target.entity_id
                ],
            )?;
        }
        Ok(())
    }

    pub fn list_project(&self, project_id: &str) -> rusqlite::Result<Vec<ObjectRef>> {
        self.list("project_id = ?1", params![project_id])
    }

    pub fn list_target(&self, target: &EntityRef) -> rusqlite::Result<Vec<ObjectRef>> {
        self.list(
            "target_type = ?1 AND target_id = ?2",
            params![target.entity_type, target.entity_id],
        )
    }

    fn list(
        &self,
        condition: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> rusqlite::Result<Vec<ObjectRef>> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT source_type, source_id, field, target_type, target_id
             FROM object_refs WHERE {condition} ORDER BY rowid"
        ))?;
        let refs = statement
            .query_map(params, |row| {
                Ok(ObjectRef {
                    source: EntityRef {
                        entity_type: row.get(0)?,
                        entity_id: row.get(1)?,
                    },
                    field: row.get(2)?,
                    target: EntityRef {
                        entity_type: row.get(3)?,
                        entity_id: row.get(4)?,
                    },
                })
            })?
            .collect();
        refs
    }
}
