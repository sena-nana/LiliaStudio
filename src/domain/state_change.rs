//! 变化：某个事件让某个对象变成什么样。变化属于事件，和参与者一起保存。

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::{
    relation::EntityRef,
    shared::{decode_json, new_id},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Place,
    /// 内容为空表示不再担任。
    Role,
    Condition,
    Learned,
    Gained,
    Lost,
    Trait,
}

impl ChangeKind {
    pub const ALL: [Self; 7] = [
        Self::Place,
        Self::Role,
        Self::Condition,
        Self::Learned,
        Self::Gained,
        Self::Lost,
        Self::Trait,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Place => "去了哪里",
            Self::Role => "身份",
            Self::Condition => "状况",
            Self::Learned => "得知",
            Self::Gained => "得到",
            Self::Lost => "失去",
            Self::Trait => "特质",
        }
    }

    /// 内容可以是对另一个对象的引用；身份引用的是所属的一方。
    pub fn has_target(self) -> bool {
        matches!(self, Self::Place | Self::Role | Self::Gained | Self::Lost)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateChange {
    /// 空字符串表示还没有保存过。
    pub id: String,
    pub event_id: String,
    pub entity: EntityRef,
    pub kind: ChangeKind,
    /// 特质的名称，或所属一方的名称；同一个名称后面的覆盖前面的。
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub target: Option<EntityRef>,
    #[serde(default)]
    pub note: String,
}

pub struct StateChangeRepository<'a> {
    connection: &'a Connection,
}

impl<'a> StateChangeRepository<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// 用 `changes` 替换一个事件的全部变化，顺序就是发生的先后。
    pub fn replace(
        &self,
        project_id: &str,
        event_id: &str,
        changes: &[StateChange],
    ) -> rusqlite::Result<()> {
        self.connection
            .execute("DELETE FROM state_changes WHERE event_id = ?1", [event_id])?;
        for (position, change) in changes.iter().enumerate() {
            let id = if change.id.is_empty() {
                new_id("change")
            } else {
                change.id.clone()
            };
            let target = change.target.as_ref();
            self.connection.execute(
                "INSERT INTO state_changes
                 (id, project_id, event_id, entity_type, entity_id, kind, key, value,
                  target_type, target_id, note, position)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    id,
                    project_id,
                    event_id,
                    change.entity.entity_type,
                    change.entity.entity_id,
                    slug(change.kind),
                    change.key,
                    change.value,
                    target.map(|target| &target.entity_type),
                    target.map(|target| &target.entity_id),
                    change.note,
                    position as i64
                ],
            )?;
        }
        Ok(())
    }

    pub fn list_project(&self, project_id: &str) -> rusqlite::Result<Vec<StateChange>> {
        self.list(
            "project_id = ?1 AND event_id IN (SELECT id FROM events WHERE deleted_at IS NULL)",
            project_id,
        )
    }

    pub fn list_event(&self, event_id: &str) -> rusqlite::Result<Vec<StateChange>> {
        self.list("event_id = ?1", event_id)
    }

    /// 变化所在的事件。
    pub fn event_of(&self, id: &str) -> rusqlite::Result<Option<String>> {
        self.connection
            .query_row(
                "SELECT event_id FROM state_changes WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()
    }

    /// 引用的对象改名后，变化里写着的名称一起更新。
    pub fn rename_target(&self, target: &EntityRef, title: &str) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE state_changes
             SET key = CASE kind WHEN 'role' THEN ?3 ELSE key END,
                 value = CASE kind WHEN 'role' THEN value ELSE ?3 END
             WHERE target_type = ?1 AND target_id = ?2",
            params![target.entity_type, target.entity_id, title],
        )?;
        Ok(())
    }

    fn list(&self, condition: &str, id: &str) -> rusqlite::Result<Vec<StateChange>> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT id, event_id, entity_type, entity_id, kind, key, value,
                    target_type, target_id, note
             FROM state_changes WHERE {condition} ORDER BY event_id, position"
        ))?;
        let changes = statement
            .query_map([id], |row| {
                let target = row
                    .get::<_, Option<String>>(7)?
                    .zip(row.get::<_, Option<String>>(8)?);
                Ok(StateChange {
                    id: row.get(0)?,
                    event_id: row.get(1)?,
                    entity: EntityRef {
                        entity_type: row.get(2)?,
                        entity_id: row.get(3)?,
                    },
                    kind: decode_json(format!("\"{}\"", row.get::<_, String>(4)?), 4)?,
                    key: row.get(5)?,
                    value: row.get(6)?,
                    target: target.map(|(entity_type, entity_id)| EntityRef {
                        entity_type,
                        entity_id,
                    }),
                    note: row.get(9)?,
                })
            })?
            .collect();
        changes
    }
}

fn slug(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Place => "place",
        ChangeKind::Role => "role",
        ChangeKind::Condition => "condition",
        ChangeKind::Learned => "learned",
        ChangeKind::Gained => "gained",
        ChangeKind::Lost => "lost",
        ChangeKind::Trait => "trait",
    }
}
