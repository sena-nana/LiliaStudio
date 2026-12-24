use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{
    relation::EntityRef,
    shared::{decode_json, encode_json, new_id, now},
};

/// 等待作者确认的内容。确认之前不进入资料。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Proposal {
    pub id: String,
    pub project_id: String,
    /// 同一次导入的同一个来源。
    pub batch_id: String,
    pub source: String,
    pub content: ProposalContent,
    pub status: ProposalStatus,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase", default)]
pub struct ProposalContent {
    /// `entry`、`character` 或 `event`。
    pub entity_type: String,
    pub entry_type: String,
    pub name: String,
    /// 在来源里的位置，从外到内的标题。
    pub path: Vec<String>,
    /// 原文，TipTap 文档。
    pub body: String,
    /// AI 从原文里认出来的字段；没有时在加入时从原文提取。
    pub aliases: Vec<String>,
    pub faction: String,
    pub time_label: String,
    pub location: String,
    /// 补充到这个已有对象，而不是新建。
    pub merge: Option<EntityRef>,
    pub selected: bool,
    /// 作者改过，AI 不再覆盖。
    pub edited: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProposalStatus {
    Pending,
    Accepted,
    Dismissed,
}

impl ProposalStatus {
    fn slug(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Dismissed => "dismissed",
        }
    }

    fn from_slug(slug: &str) -> Self {
        match slug {
            "accepted" => Self::Accepted,
            "dismissed" => Self::Dismissed,
            _ => Self::Pending,
        }
    }
}

pub struct ProposalRepository<'a> {
    connection: &'a Connection,
}

const COLUMNS: &str = "id, project_id, batch_id, source, content_json, status";

impl<'a> ProposalRepository<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// 一个来源的全部内容，按原文顺序保存。
    pub fn create_batch(
        &self,
        project_id: &str,
        source: &str,
        contents: &[ProposalContent],
    ) -> rusqlite::Result<()> {
        let batch_id = new_id("batch");
        let timestamp = now();
        for (ordinal, content) in contents.iter().enumerate() {
            self.connection.execute(
                "INSERT INTO proposals
                 (id, project_id, batch_id, source, ordinal, content_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    new_id("proposal"),
                    project_id,
                    batch_id,
                    source,
                    ordinal as i64,
                    encode_json(content)?,
                    timestamp
                ],
            )?;
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> rusqlite::Result<Option<Proposal>> {
        self.connection
            .query_row(
                &format!("SELECT {COLUMNS} FROM proposals WHERE id = ?1"),
                [id],
                map_proposal,
            )
            .optional()
    }

    /// 最近导入的来源在前，来源之内按原文顺序。
    pub fn list_pending(&self, project_id: &str) -> rusqlite::Result<Vec<Proposal>> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {COLUMNS} FROM proposals
             WHERE project_id = ?1 AND status = 'pending'
             ORDER BY created_at DESC, batch_id, ordinal"
        ))?;
        let proposals = statement.query_map([project_id], map_proposal)?.collect();
        proposals
    }

    pub fn list_dismissed(&self, project_id: &str) -> rusqlite::Result<Vec<ProposalContent>> {
        let mut statement = self.connection.prepare(
            "SELECT content_json FROM proposals WHERE project_id = ?1 AND status = 'dismissed'",
        )?;
        let contents = statement
            .query_map([project_id], |row| decode_json(row.get(0)?, 0))?
            .collect();
        contents
    }

    pub fn save_content(&self, id: &str, content: &ProposalContent) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE proposals SET content_json = ?2 WHERE id = ?1",
            params![id, encode_json(content)?],
        )?;
        Ok(())
    }

    pub fn set_status(&self, ids: &[String], status: ProposalStatus) -> rusqlite::Result<()> {
        for id in ids {
            self.connection.execute(
                "UPDATE proposals SET status = ?2 WHERE id = ?1",
                params![id, status.slug()],
            )?;
        }
        Ok(())
    }
}

fn map_proposal(row: &Row<'_>) -> rusqlite::Result<Proposal> {
    Ok(Proposal {
        id: row.get(0)?,
        project_id: row.get(1)?,
        batch_id: row.get(2)?,
        source: row.get(3)?,
        content: decode_json(row.get(4)?, 4)?,
        status: ProposalStatus::from_slug(&row.get::<_, String>(5)?),
    })
}
