use rusqlite::{functions::FunctionFlags, params, Connection};

use crate::domain::entry_rich_text::normalize_entry_rich_text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    pub sql: &'static str,
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "init",
        sql: include_str!("../../migrations/0001_init.sql"),
    },
    Migration {
        version: 2,
        name: "ai_job_queue",
        sql: include_str!("../../migrations/0002_ai_job_queue.sql"),
    },
    Migration {
        version: 3,
        name: "entry_rich_text",
        sql: include_str!("../../migrations/0003_entry_rich_text.sql"),
    },
    Migration {
        version: 4,
        name: "document_chunk_metadata",
        sql: include_str!("../../migrations/0004_document_chunk_metadata.sql"),
    },
    Migration {
        version: 5,
        name: "character_trait_deltas",
        sql: include_str!("../../migrations/0005_character_trait_deltas.sql"),
    },
    Migration {
        version: 6,
        name: "ai_job_payload",
        sql: include_str!("../../migrations/0006_ai_job_payload.sql"),
    },
    Migration {
        version: 7,
        name: "object_refs",
        sql: include_str!("../../migrations/0007_object_refs.sql"),
    },
    Migration {
        version: 8,
        name: "object_versions",
        sql: include_str!("../../migrations/0008_object_versions.sql"),
    },
    Migration {
        version: 9,
        name: "check_waivers",
        sql: include_str!("../../migrations/0009_check_waivers.sql"),
    },
    Migration {
        version: 10,
        name: "proposals",
        sql: include_str!("../../migrations/0010_proposals.sql"),
    },
    Migration {
        version: 11,
        name: "timeline",
        sql: include_str!("../../migrations/0011_timeline.sql"),
    },
    Migration {
        version: 12,
        name: "chapters",
        sql: include_str!("../../migrations/0012_chapters.sql"),
    },
];

pub fn run_migrations(connection: &mut Connection) -> rusqlite::Result<()> {
    apply(connection, MIGRATIONS)
}

fn apply(connection: &mut Connection, migrations: &[Migration]) -> rusqlite::Result<()> {
    register_migration_functions(connection)?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )?;

    let transaction = connection.transaction()?;
    for migration in migrations {
        let already_applied: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
            params![migration.version],
            |row| row.get(0),
        )?;

        if already_applied {
            continue;
        }

        transaction.execute_batch(migration.sql)?;
        transaction.execute(
            "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
            params![migration.version, migration.name],
        )?;
    }
    transaction.commit()
}

fn register_migration_functions(connection: &Connection) -> rusqlite::Result<()> {
    connection.create_scalar_function(
        "normalize_entry_rich_text",
        1,
        FunctionFlags::SQLITE_DETERMINISTIC,
        |context| {
            let value: String = context.get(0)?;
            Ok(normalize_entry_rich_text(&value))
        },
    )
}

pub fn current_schema_version(connection: &Connection) -> rusqlite::Result<i64> {
    connection.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )
}

#[cfg(test)]
mod tests {
    use crate::db::connection::open_memory_database;

    use super::{apply, current_schema_version, run_migrations, MIGRATIONS};

    #[test]
    fn migrations_are_idempotent() {
        let mut connection = open_memory_database().expect("in-memory database opens");

        run_migrations(&mut connection).expect("first migration run succeeds");
        run_migrations(&mut connection).expect("second migration run succeeds");

        assert_eq!(current_schema_version(&connection).unwrap(), 12);
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 12);
    }

    #[test]
    fn trait_numbers_become_changes_and_blank_times_stay_out_of_order() {
        let mut connection = open_memory_database().unwrap();
        apply(&mut connection, &MIGRATIONS[..10]).unwrap();
        connection
            .execute_batch(
                "INSERT INTO projects (id, name, description, created_at, updated_at)
                 VALUES ('p', '项目', '', '1', '1');
                 INSERT INTO characters
                 (id, project_id, name, aliases_json, summary, appearance, goals, motivations,
                  fears, faction, tags_json, created_at, updated_at)
                 VALUES ('c', 'p', '艾琳', '[]', '', '', '', '', '', '', '[]', '1', '1');
                 INSERT INTO events
                 (id, project_id, title, description, time_label, sort_key, start_label,
                  end_label, location, importance, outcome, tags_json, created_at, updated_at)
                 VALUES ('dated', 'p', '失窃', '', '213 年', 0, '', '', '', 1, '', '[]', '1', '1'),
                        ('blank', 'p', '传说', '', '', 0, '', '', '', 1, '', '[]', '1', '1');
                 INSERT INTO character_trait_deltas
                 (id, project_id, character_id, source_event_id, trait_name, delta, reason,
                  created_at, updated_at, deleted_at)
                 VALUES ('t1', 'p', 'c', 'dated', '责任感', 0.3, '独自承担追责。', '1', '1', NULL),
                        ('t2', 'p', 'c', 'dated', '信任', -0.5, '', '2', '2', NULL),
                        ('t3', 'p', 'c', 'dated', '勇气', 0.1, '', '3', '3', '4');",
            )
            .unwrap();

        run_migrations(&mut connection).unwrap();

        let mut statement = connection
            .prepare("SELECT key, value, note FROM state_changes ORDER BY position")
            .unwrap();
        let changes: Vec<(String, String, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            changes,
            [
                ("责任感", "", "独自承担追责，原数值 +0.3"),
                ("信任", "", "原数值 -0.5")
            ]
            .map(|(key, value, note)| (key.into(), value.into(), note.into()))
        );
        let undated: Vec<String> = connection
            .prepare("SELECT id FROM events WHERE undated")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(undated, ["blank"]);
    }
}
