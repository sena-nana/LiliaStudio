//! 作者写好的正文副本和检查出的矛盾。正文只用来检查，不在这里编辑。

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{
    relation::EntityRef,
    shared::{decode_json, encode_json, new_id, now},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub position: i64,
    /// 发生在这个事件之后；空值表示用全部资料检查。
    pub event_id: Option<String>,
    /// 每行一段，没有空行。
    pub body: String,
    /// 最近一次检查，没检查过时为空。
    pub check: Option<ChapterCheck>,
}

/// 一次检查用到了什么，之后据此判断结果是否过时。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct ChapterCheck {
    pub body: String,
    pub event_id: Option<String>,
    pub sources: Vec<CheckedSource>,
    /// 没能检查的片段，记下开头的文字。
    pub missed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct CheckedSource {
    pub entity: EntityRef,
    pub title: String,
    pub fingerprint: String,
}

/// 正文与设定的一处矛盾。`quote` 和 `basis` 都是原文。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: String,
    pub chapter_id: String,
    pub quote: String,
    /// 一句话说明矛盾。
    pub note: String,
    pub basis: String,
    pub entity: EntityRef,
    pub entity_title: String,
    pub resolution: Resolution,
    /// 都保留的原因。
    pub reason: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Resolution {
    #[default]
    Open,
    /// 由作者在写作软件里改正文。
    Text,
    /// 改设定。
    Setting,
    Kept,
}

impl Resolution {
    fn slug(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Text => "text",
            Self::Setting => "setting",
            Self::Kept => "kept",
        }
    }

    fn from_slug(slug: &str) -> Self {
        match slug {
            "text" => Self::Text,
            "setting" => Self::Setting,
            "kept" => Self::Kept,
            _ => Self::Open,
        }
    }
}

pub struct ChapterRepository<'a> {
    connection: &'a Connection,
}

const COLUMNS: &str = "id, project_id, title, position, event_id, body, check_json";

impl<'a> ChapterRepository<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// 排在已有章节之后。
    pub fn create(
        &self,
        project_id: &str,
        title: &str,
        body: &str,
        event_id: Option<&str>,
    ) -> rusqlite::Result<String> {
        let id = new_id("chapter");
        self.connection.execute(
            "INSERT INTO chapters
             (id, project_id, title, position, event_id, body, created_at, updated_at)
             VALUES (?1, ?2, ?3,
                     (SELECT COALESCE(MAX(position), 0) + 1 FROM chapters WHERE project_id = ?2),
                     ?4, ?5, ?6, ?6)",
            params![id, project_id, title, event_id, body, now()],
        )?;
        Ok(id)
    }

    pub fn get(&self, id: &str) -> rusqlite::Result<Option<Chapter>> {
        self.connection
            .query_row(
                &format!("SELECT {COLUMNS} FROM chapters WHERE id = ?1 AND deleted_at IS NULL"),
                [id],
                map_chapter,
            )
            .optional()
    }

    pub fn list_project(&self, project_id: &str) -> rusqlite::Result<Vec<Chapter>> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {COLUMNS} FROM chapters
             WHERE project_id = ?1 AND deleted_at IS NULL ORDER BY position, id"
        ))?;
        let chapters = statement.query_map([project_id], map_chapter)?.collect();
        chapters
    }

    pub fn save(&self, chapter: &Chapter) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE chapters
             SET title = ?2, position = ?3, event_id = ?4, body = ?5, check_json = ?6,
                 updated_at = ?7
             WHERE id = ?1",
            params![
                chapter.id,
                chapter.title,
                chapter.position,
                chapter.event_id,
                chapter.body,
                chapter.check.as_ref().map(encode_json).transpose()?,
                now()
            ],
        )?;
        Ok(())
    }

    pub fn set_deleted(&self, id: &str, deleted: bool) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE chapters SET deleted_at = ?2 WHERE id = ?1",
            params![id, deleted.then(now)],
        )?;
        Ok(())
    }

    /// 一个项目里全部章节的发现，按正文里的先后。
    pub fn findings(&self, project_id: &str) -> rusqlite::Result<Vec<Finding>> {
        let mut statement = self.connection.prepare(
            "SELECT f.id, f.chapter_id, f.quote, f.note, f.basis, f.entity_type, f.entity_id,
                    f.entity_title, f.resolution, f.reason
             FROM chapter_findings f JOIN chapters c ON c.id = f.chapter_id
             WHERE c.project_id = ?1 AND c.deleted_at IS NULL
             ORDER BY c.position, f.position",
        )?;
        let findings = statement
            .query_map([project_id], |row| {
                Ok(Finding {
                    id: row.get(0)?,
                    chapter_id: row.get(1)?,
                    quote: row.get(2)?,
                    note: row.get(3)?,
                    basis: row.get(4)?,
                    entity: EntityRef {
                        entity_type: row.get(5)?,
                        entity_id: row.get(6)?,
                    },
                    entity_title: row.get(7)?,
                    resolution: Resolution::from_slug(&row.get::<_, String>(8)?),
                    reason: row.get(9)?,
                })
            })?
            .collect();
        findings
    }

    /// 编号为空的是新发现。
    pub fn replace_findings(&self, chapter_id: &str, findings: &[Finding]) -> rusqlite::Result<()> {
        self.connection.execute(
            "DELETE FROM chapter_findings WHERE chapter_id = ?1",
            [chapter_id],
        )?;
        for (position, finding) in findings.iter().enumerate() {
            let id = if finding.id.is_empty() {
                new_id("finding")
            } else {
                finding.id.clone()
            };
            self.connection.execute(
                "INSERT INTO chapter_findings
                 (id, chapter_id, quote, note, basis, entity_type, entity_id, entity_title,
                  resolution, reason, position)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    id,
                    chapter_id,
                    finding.quote,
                    finding.note,
                    finding.basis,
                    finding.entity.entity_type,
                    finding.entity.entity_id,
                    finding.entity_title,
                    finding.resolution.slug(),
                    finding.reason,
                    position as i64
                ],
            )?;
        }
        Ok(())
    }

    pub fn settle(&self, id: &str, resolution: Resolution, reason: &str) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE chapter_findings SET resolution = ?2, reason = ?3 WHERE id = ?1",
            params![id, resolution.slug(), reason],
        )?;
        Ok(())
    }
}

fn map_chapter(row: &Row<'_>) -> rusqlite::Result<Chapter> {
    Ok(Chapter {
        id: row.get(0)?,
        project_id: row.get(1)?,
        title: row.get(2)?,
        position: row.get(3)?,
        event_id: row.get(4)?,
        body: row.get(5)?,
        check: row
            .get::<_, Option<String>>(6)?
            .map(|json| decode_json(json, 6))
            .transpose()?,
    })
}
