use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, Transaction, TransactionBehavior};

use std::sync::atomic::{AtomicU64, Ordering};

const VERSION: i64 = 7;

/// 任务数据库无法正常加载，供命令行单独展示恢复提示。
#[derive(Debug)]
pub struct TaskDatabaseError(String);

impl std::fmt::Display for TaskDatabaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TaskDatabaseError {}

// SQLite 是同步接口。多线程运行时让出执行器线程，单线程测试和普通线程直接执行。
pub(crate) fn blocking<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    if Handle::try_current()
        .is_ok_and(|handle| handle.runtime_flavor() == RuntimeFlavor::MultiThread)
    {
        tokio::task::block_in_place(work)
    } else {
        work()
    }
}

#[derive(Clone)]
pub(crate) struct Store(Arc<Mutex<Database>>, Arc<AtomicU64>);

struct Database {
    connection: Connection,
    failed: bool,
}

impl Store {
    pub(crate) fn check_version(path: &Path) -> Result<()> {
        blocking(|| {
            if path.try_exists()? {
                // 拒绝其他版本前不以读写方式打开，避免关闭连接时合并已有的 WAL。
                let db =
                    Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
                let version: i64 = db
                    .pragma_query_value(None, "user_version", |row| row.get(0))
                    .with_context(|| {
                        TaskDatabaseError(format!(
                            "无法读取任务数据库版本。数据库位于 {}",
                            cloud139::display_native_path(path)
                        ))
                    })?;
                ensure!(
                    version == VERSION,
                    TaskDatabaseError(format!(
                        "不支持任务数据库版本 {version}，仅支持版本 {VERSION}。数据库位于 {}",
                        cloud139::display_native_path(path)
                    ))
                );
            }
            Ok(())
        })
    }

    pub(crate) fn open(path: &Path) -> Result<Self> {
        Self::check_version(path)?;
        blocking(|| Self::open_inner(path)).with_context(|| {
            TaskDatabaseError(format!(
                "无法初始化任务数据库 {}",
                cloud139::display_native_path(path)
            ))
        })
    }

    fn open_inner(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            std::fs::create_dir_all(parent)?;
            // 仅在建表和版本号一起提交后发布新库，初始化中断不会留下半成品。
            let file = tempfile::NamedTempFile::new_in(parent)?;
            {
                let mut db = Connection::open(file.path())?;
                let tx = db.transaction()?;
                tx.execute_batch(include_str!("schema.sql"))?;
                tx.pragma_update(None, "user_version", VERSION)?;
                tx.commit()?;
            }
            file.persist_noclobber(path)?;
        }
        let connection =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        ensure!(
            connection.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?
                == VERSION,
            "任务数据库版本已变化"
        );
        let check: String = connection.pragma_query_value(None, "quick_check", |row| row.get(0))?;
        ensure!(check == "ok", "任务数据库完整性检查失败");
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        Ok(Self(
            Arc::new(Mutex::new(Database {
                connection,
                failed: false,
            })),
            Arc::new(AtomicU64::new(0)),
        ))
    }

    pub(crate) fn read<T>(&self, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        blocking(|| {
            let database = self
                .0
                .lock()
                .map_err(|_| anyhow::anyhow!("任务数据库锁已损坏"))?;
            read(&database.connection)
        })
    }

    pub(crate) fn write<T>(&self, write: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        blocking(|| {
            let mut database = self
                .0
                .lock()
                .map_err(|_| anyhow::anyhow!("任务数据库锁已损坏"))?;
            ensure!(
                !database.failed,
                "任务数据库写入已停止，请检查磁盘后重启服务"
            );
            let before = database.connection.total_changes();
            let result = (|| {
                let transaction = database
                    .connection
                    .transaction_with_behavior(TransactionBehavior::Immediate)?;
                let result = write(&transaction)?;
                transaction.commit().context("任务数据库提交失败")?;
                Ok(result)
            })();
            if let Err(error) = &result {
                let error: &anyhow::Error = error;
                if error.downcast_ref::<rusqlite::Error>().is_some() {
                    database.failed = true;
                }
            }
            if result.is_ok() && database.connection.total_changes() != before {
                self.1.fetch_add(1, Ordering::Release);
            }
            result
        })
    }

    pub(crate) fn generation(&self) -> u64 {
        self.1.load(Ordering::Acquire)
    }

    pub(crate) fn parallelism(&self) -> Result<u8> {
        self.read(|connection| {
            Ok(connection.query_row(
                "SELECT parallelism FROM service_settings WHERE id=1",
                [],
                |row| row.get(0),
            )?)
        })
    }
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
mod tests;
