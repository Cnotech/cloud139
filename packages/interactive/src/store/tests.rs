use super::*;

#[test]
fn refuses_unsupported_and_corrupt_stores_without_mutating_files() -> Result<()> {
    let directory = tempfile::tempdir()?;
    for version in 0..=VERSION + 1 {
        if version == VERSION {
            continue;
        }
        let path = directory.path().join(format!("tasks-{version}.sqlite3"));
        let db = Connection::open(&path)?;
        db.execute_batch("CREATE TABLE sample(value TEXT); INSERT INTO sample VALUES('保留');")?;
        db.pragma_update(None, "user_version", version)?;
        drop(db);
        let saved = std::fs::read(&path)?;
        let error = Store::open(&path).err().expect("应拒绝其他版本");
        assert!(format!("{error:#}").contains(&format!("不支持任务数据库版本 {version}")));
        assert!(error.is::<TaskDatabaseError>());
        assert_eq!(std::fs::read(&path)?, saved);
    }

    let broken = directory.path().join("corrupt.sqlite3");
    std::fs::write(&broken, b"corrupt").unwrap();
    let error = Store::open(&broken).err().expect("应拒绝损坏的数据库");
    assert!(error.is::<TaskDatabaseError>());
    assert!(error.to_string().contains("无法读取任务数据库版本"));
    assert_eq!(std::fs::read(&broken).unwrap(), b"corrupt");
    Ok(())
}

#[test]
fn deferred_commit_failure_latches_read_only_and_rolls_back() {
    let directory = tempfile::tempdir().unwrap();
    let database = Store::open(&directory.path().join("queue.sqlite3")).unwrap();
    database
        .write(|tx| {
            tx.execute_batch(
                "CREATE TABLE sample(
            id INTEGER REFERENCES service_settings(id) DEFERRABLE INITIALLY DEFERRED
        )",
            )?;
            Ok(())
        })
        .unwrap();
    assert!(
        database
            .write(|tx| {
                tx.execute("UPDATE service_settings SET parallelism=16", [])?;
                tx.execute("INSERT INTO sample VALUES(999)", [])?;
                Ok(())
            })
            .is_err()
    );
    assert_eq!(database.parallelism().unwrap(), 5);
    assert!(
        database
            .write(|tx| {
                tx.execute("UPDATE service_settings SET parallelism=1", [])?;
                Ok(())
            })
            .is_err()
    );
}

#[test]
fn full_database_latches_new_writes() {
    let directory = tempfile::tempdir().unwrap();
    let database = Store::open(&directory.path().join("queue.sqlite3")).unwrap();
    database
        .read(|conn| {
            let pages: u32 = conn.pragma_query_value(None, "page_count", |row| row.get(0))?;
            conn.pragma_update(None, "max_page_count", pages)?;
            Ok(())
        })
        .unwrap();
    assert!(database.write(|tx| {
        tx.execute("INSERT INTO requests(account,id,fingerprint,job) VALUES('a','k',hex(zeroblob(1048576)),'')", [])?;
        Ok(())
    }).is_err());
    assert!(database.write(|_| Ok(())).is_err());
    assert_eq!(database.parallelism().unwrap(), 5);
}

#[test]
fn current_schema_reopens_with_settings_and_removal_index() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("tasks.sqlite3");
    let store = Store::open(&path)?;
    assert_eq!(store.parallelism()?, 5);
    store.write(|tx| {
        tx.execute("UPDATE service_settings SET parallelism=9", [])?;
        Ok(())
    })?;
    drop(store);
    let reopened = Store::open(&path)?;
    assert_eq!(reopened.parallelism()?, 9);
    reopened.read(|db| {
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?,
            VERSION
        );
        let plan: String = db.query_row(
            "EXPLAIN QUERY PLAN SELECT json_extract(step,'$.source.path') FROM items
             WHERE account=?1 AND state='done' AND json_extract(step,'$.op')='Remove'
             AND json_extract(step,'$.source.id')=?2 ORDER BY rowid DESC LIMIT 1",
            ["account", "item"],
            |row| row.get(3),
        )?;
        assert!(plan.contains("completed_removals"), "{plan}");
        Ok(())
    })?;
    Ok(())
}

#[test]
fn invalid_schema_settings_and_integrity_are_diagnosed_before_writing() -> Result<()> {
    let root = tempfile::tempdir()?;
    for (index, (sql, message)) in [
        ("DROP TABLE items", "表结构异常"),
        ("ALTER TABLE rules DROP COLUMN last_error", "表结构异常"),
        ("DROP INDEX items_recent", "缺少必要的队列索引"),
        ("DROP INDEX jobs_priority", "缺少必要的队列索引"),
        ("DELETE FROM service_settings", "缺少有效的服务设置"),
        (
            // 在临时库中留下无所属表的数据页。
            "CREATE TABLE probe(x); PRAGMA writable_schema=ON; DELETE FROM sqlite_schema WHERE name='probe'",
            "完整性检查失败",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let path = root.path().join(format!("{index}.sqlite3"));
        let db = Connection::open(&path)?;
        db.execute_batch(include_str!("schema.sql"))?;
        db.pragma_update(None, "user_version", VERSION)?;
        db.execute_batch(sql)?;
        drop(db);
        let original = std::fs::read(&path)?;
        let error = Store::open(&path).err().expect("应拒绝损坏的数据库");
        assert!(error.is::<TaskDatabaseError>(), "{error:#}");
        assert!(error.to_string().contains(message), "{error:#}");
        assert_eq!(std::fs::read(&path)?, original);
    }
    Ok(())
}

#[test]
fn optional_index_absence_does_not_trigger_cleanup() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("tasks.sqlite3");
    let store = Store::open(&path)?;
    store.write(|tx| {
        tx.execute_batch("DROP INDEX jobs_history")?;
        Ok(())
    })?;
    drop(store);
    assert_eq!(Store::open(&path)?.parallelism()?, 5);
    Ok(())
}

#[test]
fn environmental_failures_never_recommend_cleaning() -> Result<()> {
    use rusqlite::ffi;
    let root = tempfile::tempdir()?;
    let path = root.path();
    let error = Store::open(path).err().expect("目录不能用作数据库");
    assert!(!error.is::<TaskDatabaseError>());
    for (code, message) in [
        (ffi::SQLITE_BUSY, "占用"),
        (ffi::SQLITE_LOCKED, "占用"),
        (ffi::SQLITE_PERM, "权限"),
        (ffi::SQLITE_READONLY, "权限"),
        (ffi::SQLITE_CANTOPEN, "权限"),
        (ffi::SQLITE_FULL, "空间不足"),
        (ffi::SQLITE_IOERR, "磁盘"),
        (ffi::SQLITE_ERROR, "状态目录"),
    ] {
        let source = rusqlite::Error::SqliteFailure(ffi::Error::new(code), None);
        let error = check::diagnose(source.into(), path, "无法初始化任务数据库");
        assert!(!error.is::<TaskDatabaseError>());
        assert!(error.is::<rusqlite::Error>());
        assert!(error.to_string().contains(message), "{error:#}");
    }
    Ok(())
}
