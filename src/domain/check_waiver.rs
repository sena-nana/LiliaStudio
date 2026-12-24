use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::shared::now;

/// 作者决定有意保留的检查问题。内容指纹对不上时不再有效。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CheckWaiver {
    pub issue_key: String,
    pub fingerprint: String,
    pub reason: String,
}

pub struct CheckWaiverRepository<'a> {
    connection: &'a Connection,
}

impl<'a> CheckWaiverRepository<'a> {
    pub fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    pub fn save(&self, project_id: &str, waiver: &CheckWaiver) -> rusqlite::Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO check_waivers
             (project_id, issue_key, fingerprint, reason, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                project_id,
                waiver.issue_key,
                waiver.fingerprint,
                waiver.reason,
                now()
            ],
        )?;
        Ok(())
    }

    pub fn remove(&self, project_id: &str, issue_key: &str) -> rusqlite::Result<()> {
        self.connection.execute(
            "DELETE FROM check_waivers WHERE project_id = ?1 AND issue_key = ?2",
            params![project_id, issue_key],
        )?;
        Ok(())
    }

    pub fn list_project(&self, project_id: &str) -> rusqlite::Result<Vec<CheckWaiver>> {
        let mut statement = self.connection.prepare(
            "SELECT issue_key, fingerprint, reason FROM check_waivers
             WHERE project_id = ?1 ORDER BY created_at",
        )?;
        let waivers = statement
            .query_map([project_id], |row| {
                Ok(CheckWaiver {
                    issue_key: row.get(0)?,
                    fingerprint: row.get(1)?,
                    reason: row.get(2)?,
                })
            })?
            .collect();
        waivers
    }
}
