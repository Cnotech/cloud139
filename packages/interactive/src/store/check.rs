use super::{TaskDatabaseError, VERSION};
use anyhow::{Result, ensure};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use std::{collections::BTreeSet, path::Path};

fn damaged(path: &Path, reason: &str) -> TaskDatabaseError {
    TaskDatabaseError(format!(
        "{reason}。数据库位于 {}",
        cloud139::display_native_path(path)
    ))
}

pub(super) fn diagnose(error: anyhow::Error, path: &Path, action: &str) -> anyhow::Error {
    if error.is::<TaskDatabaseError>() {
        return error;
    }
    let code = error
        .downcast_ref::<rusqlite::Error>()
        .and_then(rusqlite::Error::sqlite_error_code);
    let reason = match code {
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => {
            return error.context(damaged(path, action));
        }
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => "数据库正被占用，请稍后重试",
        Some(ErrorCode::DiskFull) => "磁盘空间不足",
        Some(ErrorCode::PermissionDenied | ErrorCode::ReadOnly | ErrorCode::CannotOpen) => {
            "请检查路径和读写权限"
        }
        Some(ErrorCode::SystemIoFailure) => "请检查磁盘和文件系统",
        _ if error.is::<std::io::Error>() => "",
        _ => "请检查状态目录和磁盘",
    };
    let mut message = format!("{action} {}", cloud139::display_native_path(path));
    if !reason.is_empty() {
        message.push_str("  ·  ");
        message.push_str(reason);
    }
    error.context(message)
}

pub(super) fn existing(path: &Path) -> Result<()> {
    if !path
        .try_exists()
        .map_err(|e| diagnose(e.into(), path, "无法访问任务数据库"))?
    {
        return Ok(());
    }
    // 拒绝异常库之前只读检查，避免关闭读写连接时合并已有的 WAL。
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| diagnose(e.into(), path, "无法打开任务数据库"))?;
    let version: i64 = db
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|e| diagnose(e.into(), path, "无法读取任务数据库版本"))?;
    ensure!(
        version == VERSION,
        damaged(
            path,
            &format!("不支持任务数据库版本 {version}，仅支持版本 {VERSION}")
        )
    );
    validate(&db, path).map_err(|error| diagnose(error, path, "无法检查任务数据库"))
}

fn validate(db: &Connection, path: &Path) -> Result<()> {
    // 直接从建库脚本取得必需的列，避免另行维护表结构或比较 SQL 文本。
    let reference = Connection::open_in_memory()?;
    reference.execute_batch(include_str!("schema.sql"))?;
    let expected = columns(&reference)?;
    let actual = columns(db)?;
    if let Some((table, column, ..)) = expected.difference(&actual).next() {
        anyhow::bail!(damaged(
            path,
            &format!("任务数据库表结构异常（{table}.{column}）")
        ));
    }
    // 队列查询显式使用 INDEXED BY。只有这些索引缺失时，查询才无法执行。
    let indexes: bool = db.query_row(
        "SELECT count(*) = 4 FROM sqlite_schema WHERE type='index' AND (
            (tbl_name='items' AND name IN ('items_active','items_recent','items_waiting'))
            OR (tbl_name='jobs' AND name='jobs_priority'))",
        [],
        |row| row.get(0),
    )?;
    ensure!(indexes, damaged(path, "任务数据库缺少必要的队列索引"));
    let check: String = db.pragma_query_value(None, "quick_check", |row| row.get(0))?;
    ensure!(check == "ok", damaged(path, "任务数据库完整性检查失败"));

    let settings: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM service_settings WHERE id=1
            AND typeof(parallelism)='integer' AND parallelism BETWEEN 1 AND 16
            AND typeof(revision)='integer' AND revision>=0)",
        [],
        |row| row.get(0),
    )?;
    ensure!(settings, damaged(path, "任务数据库缺少有效的服务设置"));
    Ok(())
}

fn columns(db: &Connection) -> rusqlite::Result<BTreeSet<(String, String, String, i64)>> {
    db.prepare(
        "SELECT t.name, c.name, c.type, c.pk FROM sqlite_schema t
        JOIN pragma_table_info(t.name) c WHERE t.type='table' AND t.name NOT LIKE 'sqlite_%'",
    )?
    .query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?
    .collect()
}
