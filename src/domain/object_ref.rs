use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::relation::EntityRef;

/// 正文里的 `@` 引用；这类行由正文派生，不单独编辑。
pub const MENTION_FIELD: &str = "mention";

/// 可以指向对象的文字字段。文字列始终保存显示用的名称，引用另存一行。
#[derive(Debug)]
pub struct LinkField {
    pub source_type: &'static str,
    pub name: &'static str,
    pub label: &'static str,
    pub(crate) table: &'static str,
    targets: &'static [&'static str],
}

const PLACES: &[&str] = &["entry"];
const ANYTHING: &[&str] = &["entry", "character", "event"];

pub const LINK_FIELDS: [LinkField; 5] = [
    link_field("character", "faction", "阵营", "characters", PLACES),
    link_field("event", "location", "地点", "events", PLACES),
    link_field("axiom", "subject", "主语", "axioms", ANYTHING),
    link_field("axiom", "object", "宾语", "axioms", ANYTHING),
    link_field("axiom", "scope_location", "适用地点", "axioms", PLACES),
];

const fn link_field(
    source_type: &'static str,
    name: &'static str,
    label: &'static str,
    table: &'static str,
    targets: &'static [&'static str],
) -> LinkField {
    LinkField {
        source_type,
        name,
        label,
        table,
        targets,
    }
}

/// 对象所在的表，以及其中能写 `@` 引用的长文字列。
/// 这些列存 TipTap 文档；没有引用和格式时也可以是纯文字。
pub(crate) fn text_columns(entity_type: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match entity_type {
        "entry" => ("entries", &["summary", "body"]),
        "character" => (
            "characters",
            &[
                "summary",
                "appearance",
                "goals",
                "motivations",
                "fears",
                "voice",
            ],
        ),
        "event" => ("events", &["description", "outcome"]),
        "axiom" => ("axioms", &["natural_language"]),
        _ => return None,
    })
}

impl LinkField {
    pub fn find(source_type: &str, name: &str) -> Option<&'static Self> {
        LINK_FIELDS
            .iter()
            .find(|field| field.source_type == source_type && field.name == name)
    }

    pub fn accepts(&self, target: &EntityRef) -> bool {
        self.targets.contains(&target.entity_type.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FieldLink {
    pub field: String,
    pub target: EntityRef,
}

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

    pub fn list_source(&self, source: &EntityRef) -> rusqlite::Result<Vec<ObjectRef>> {
        self.list(
            "source_type = ?1 AND source_id = ?2",
            params![source.entity_type, source.entity_id],
        )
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
