use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

use rusqlite::Connection;

use crate::db::{
    backup::{back_up_daily, restore_backup},
    connection::open_database,
    migrations::run_migrations,
};

pub struct AppState {
    database: Mutex<Connection>,
}

impl AppState {
    pub fn initialize(app_data_dir: PathBuf) -> anyhow::Result<Self> {
        fs::create_dir_all(&app_data_dir)?;
        let db_path = app_data_dir.join("ameya.db");
        let existing = db_path.exists();
        let mut connection = open_database(db_path)?;
        if existing {
            // 在升级结构之前备份。磁盘已满等失败不应妨碍打开资料，设置里的备份列表会显示缺了哪天。
            let _ = back_up_daily(&connection, &app_data_dir);
        }
        run_migrations(&mut connection)?;
        Ok(Self {
            database: Mutex::new(connection),
        })
    }

    pub fn with_database<T>(
        &self,
        action: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        let connection = self
            .database
            .lock()
            .map_err(|_| "database lock is poisoned".to_string())?;
        action(&connection).map_err(|error| error.to_string())
    }

    pub fn restore_backup(&self, data_dir: &Path, name: &str) -> Result<(), String> {
        let mut connection = self
            .database
            .lock()
            .map_err(|_| "database lock is poisoned".to_string())?;
        restore_backup(&mut connection, data_dir, name)
            .map_err(|error| format!("恢复备份失败：{error}"))?;
        run_migrations(&mut connection).map_err(|error| format!("升级备份失败：{error}"))
    }

    /// 在单个事务里执行 `action`；返回错误时整体回滚。
    pub fn with_transaction<T>(
        &self,
        action: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        self.with_database(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let value = action(&transaction)?;
            transaction.commit()?;
            Ok(value)
        })
    }
}
