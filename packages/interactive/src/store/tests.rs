use super::*;

#[test]
fn refuses_newer_and_corrupt_stores_without_mutating_files() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("newer.sqlite3");
    let database = Connection::open(&path).unwrap();
    database
        .pragma_update(None, "user_version", VERSION + 1)
        .unwrap();
    drop(database);
    let saved = std::fs::read(&path).unwrap();
    assert!(Store::open(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), saved);

    let broken = directory.path().join("corrupt.sqlite3");
    std::fs::write(&broken, b"corrupt").unwrap();
    assert!(Store::open(&broken).is_err());
    assert_eq!(std::fs::read(&broken).unwrap(), b"corrupt");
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
fn migration_backs_up_the_previous_version_including_wal_commits() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("queue.sqlite3");
    let old = Connection::open(&path).unwrap();
    old.pragma_update(None, "journal_mode", "WAL").unwrap();
    old.execute_batch(
        "CREATE TABLE legacy_state(value TEXT);
         INSERT INTO legacy_state VALUES('旧版数据');",
    )
    .unwrap();

    let migrated = Store::open(&path).unwrap();
    let version = migrated
        .read(|db| Ok(db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?))
        .unwrap();
    assert_eq!(version, VERSION);
    assert_eq!(migrated.parallelism().unwrap(), 5);

    let backup_path = path.with_extension("sqlite3.v0.backup");
    let backup =
        Connection::open_with_flags(&backup_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let version: i64 = backup
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    let value: String = backup
        .query_row("SELECT value FROM legacy_state", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 0);
    assert_eq!(value, "旧版数据");
    assert!(!backup.table_exists(None, "service_settings").unwrap());

    drop(backup);
    drop(migrated);
    let saved = std::fs::read(&backup_path).unwrap();
    Store::open(&path).unwrap();
    assert_eq!(std::fs::read(&backup_path).unwrap(), saved);
}

#[test]
fn failed_migration_preserves_version_and_readable_backup() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("queue.sqlite3");
    let old = Connection::open(&path).unwrap();
    old.execute_batch(
        "CREATE TABLE requests(incompatible TEXT);
         INSERT INTO requests VALUES('保留');",
    )
    .unwrap();
    drop(old);

    let error = Store::open(&path).err().unwrap();
    assert!(error.to_string().contains("无法初始化任务数据库"));
    for retained in [path.clone(), path.with_extension("sqlite3.v0.backup")] {
        let db = Connection::open_with_flags(&retained, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
        let version: i64 = db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        let value: String = db
            .query_row("SELECT incompatible FROM requests", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 0);
        assert_eq!(value, "保留");
        assert!(!db.table_exists(None, "service_settings").unwrap());
        assert!(!db.table_exists(None, "jobs").unwrap());
    }
}

#[test]
fn upgrades_v2_without_resuming_paused_writes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("tasks.sqlite3");
    let old = Connection::open(&path)?;
    old.execute_batch(include_str!("schema.sql"))?;
    old.execute_batch(include_str!("v2.sql"))?;
    for (id, op, state) in [
        ("1", "Rename", "waiting"),
        ("2", "Copy", "paused"),
        ("3", "Download", "waiting"),
        ("4", "Purge", "unknown"),
    ] {
        old.execute(
            "INSERT INTO jobs(account,id,priority,created) VALUES('a',?1,1,1)",
            [id],
        )?;
        old.execute(
            "INSERT INTO items(account,job,id,ordinal,priority,step,state)
            VALUES('a',?1,?1,0,1,json_object('op',?2),?3)",
            [id, op, state],
        )?;
    }
    drop(old);
    let store = Store::open(&path)?;
    store.read(|db| {
        let mut query = db.prepare("SELECT background FROM jobs ORDER BY id")?;
        let flags = query
            .query_map([], |row| row.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!(flags, [1, 0, 0, 1]);
        Ok(())
    })?;
    assert!(path.with_extension("sqlite3.v2.backup").exists());
    Ok(())
}

#[test]
fn upgrades_v1_once_preserving_settings_and_backup() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("tasks.sqlite3");
    let old = Connection::open(&path)?;
    old.execute_batch(include_str!("schema.sql"))?;
    old.execute("UPDATE service_settings SET parallelism=9", [])?;
    drop(old);
    for _ in 0..2 {
        let store = Store::open(&path)?;
        assert_eq!(store.parallelism()?, 9);
        store.read(|db| {
            assert_eq!(
                db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?,
                VERSION
            );
            assert!(
                db.prepare("SELECT retry_at,checks,copy_before FROM items")
                    .is_ok()
            );
            Ok(())
        })?;
    }
    let backup = Connection::open(path.with_extension("sqlite3.v1.backup"))?;
    assert_eq!(
        backup.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?,
        1
    );
    Ok(())
}

#[test]
fn v3_removal_history_uses_the_source_index() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("tasks.sqlite3");
    let old = Connection::open(&path)?;
    old.execute_batch(include_str!("schema.sql"))?;
    old.execute_batch(include_str!("v2.sql"))?;
    old.execute_batch(include_str!("v3.sql"))?;
    drop(old);
    Store::open(&path)?.read(|db| {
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
    assert!(path.with_extension("sqlite3.v3.backup").exists());
    Ok(())
}
