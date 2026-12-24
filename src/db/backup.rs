//! 本地自动备份：每天首次打开时存一份完整数据库，保留最近几份。

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use rusqlite::{backup::Backup as Copy, Connection};
use time::{macros::format_description, OffsetDateTime};

const DIRECTORY: &str = "backups";
const KEPT_DAYS: usize = 7;
const EXTENSION: &str = "db";
/// 恢复备份之前的资料，只保留最近一次。
const BEFORE_RESTORE: &str = "before-restore";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Backup {
    /// 日期（`2026-01-31`），或 [`BEFORE_RESTORE`]。
    pub name: String,
    pub before_restore: bool,
}

pub fn list_backups(data_dir: &Path) -> io::Result<Vec<Backup>> {
    let entries = match fs::read_dir(data_dir.join(DIRECTORY)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut backups = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let name = path.file_stem().and_then(|name| name.to_str());
        if let (Some(name), Some(EXTENSION)) = (name, path.extension().and_then(|e| e.to_str())) {
            backups.push(Backup {
                name: name.into(),
                before_restore: name == BEFORE_RESTORE,
            });
        }
    }
    backups.sort_by(|a, b| (a.before_restore, &b.name).cmp(&(b.before_restore, &a.name)));
    Ok(backups)
}

/// 今天还没有备份时存一份，并清理过旧的。
pub fn back_up_daily(connection: &Connection, data_dir: &Path) -> anyhow::Result<()> {
    let today = OffsetDateTime::now_utc().format(format_description!("[year]-[month]-[day]"))?;
    if path(data_dir, &today).exists() {
        return Ok(());
    }
    write(connection, data_dir, &today)?;
    let daily = list_backups(data_dir)?
        .into_iter()
        .filter(|backup| !backup.before_restore);
    for old in daily.skip(KEPT_DAYS) {
        fs::remove_file(path(data_dir, &old.name))?;
    }
    Ok(())
}

/// 用备份替换全部内容；替换前先把现在的资料另存一份。
pub fn restore_backup(
    connection: &mut Connection,
    data_dir: &Path,
    name: &str,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        list_backups(data_dir)?
            .iter()
            .any(|backup| backup.name == name),
        "备份不存在"
    );
    // 先读入内存：要恢复的可能正是接下来会被覆盖的那份。
    let mut chosen = Connection::open_in_memory()?;
    copy(&Connection::open(path(data_dir, name))?, &mut chosen)?;
    write(connection, data_dir, BEFORE_RESTORE)?;
    copy(&chosen, connection)
}

fn path(data_dir: &Path, name: &str) -> PathBuf {
    data_dir.join(DIRECTORY).join(format!("{name}.{EXTENSION}"))
}

/// 写完整份再改名，中途失败不会留下残缺的备份。
fn write(connection: &Connection, data_dir: &Path, name: &str) -> anyhow::Result<()> {
    fs::create_dir_all(data_dir.join(DIRECTORY))?;
    let partial = data_dir.join(DIRECTORY).join(format!("{name}.partial"));
    if partial.exists() {
        fs::remove_file(&partial)?;
    }
    connection.execute("VACUUM INTO ?1", [partial.to_string_lossy()])?;
    fs::rename(partial, path(data_dir, name))?;
    Ok(())
}

fn copy(from: &Connection, to: &mut Connection) -> anyhow::Result<()> {
    Copy::new(from, to)?.run_to_completion(1000, std::time::Duration::ZERO, None)?;
    Ok(())
}
