use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, Transaction, TransactionBehavior};

const VERSION: i64 = 1;

#[derive(Clone)]
pub(crate) struct Store(Arc<Mutex<Database>>);

struct Database {
    connection: Connection,
    failed: bool,
}

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        Self::open_inner(path).with_context(|| format!("无法初始化任务数据库 {}", path.display()))
    }

    fn open_inner(path: &Path) -> Result<Self> {
        let existed = path.try_exists()?;
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        if !existed {
            let mut options = std::fs::OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options.open(path)?;
        }
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        ensure!(
            version <= VERSION,
            "任务数据库版本 {version} 高于支持的 {VERSION}"
        );
        let check: String = connection.pragma_query_value(None, "quick_check", |row| row.get(0))?;
        ensure!(check == "ok", "任务数据库完整性检查失败");
        if version < VERSION {
            if existed {
                let backup = path.with_extension(format!("sqlite3.v{version}.backup"));
                if !backup.try_exists()? {
                    let temporary = tempfile::NamedTempFile::new_in(
                        path.parent()
                            .filter(|parent| !parent.as_os_str().is_empty())
                            .unwrap_or_else(|| Path::new(".")),
                    )?;
                    connection.execute(
                        "VACUUM INTO ?1",
                        [temporary.path().to_str().context("无效的备份路径")?],
                    )?;
                    temporary.as_file().sync_all()?;
                    temporary.persist_noclobber(backup)?;
                }
            }
            let migration = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            migration.execute_batch(include_str!("schema.sql"))?;
            migration.commit()?;
        }
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        Ok(Self(Arc::new(Mutex::new(Database {
            connection,
            failed: false,
        }))))
    }

    pub(crate) fn read<T>(&self, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let database = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("任务数据库锁已损坏"))?;
        read(&database.connection)
    }

    pub(crate) fn write<T>(&self, write: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut database = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("任务数据库锁已损坏"))?;
        ensure!(
            !database.failed,
            "任务数据库写入已停止，请检查磁盘后重启服务"
        );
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
        result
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
