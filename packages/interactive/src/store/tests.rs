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
        assert!(error.to_string().contains("cloud139 clean"));
        assert_eq!(std::fs::read(&path)?, saved);
    }

    let broken = directory.path().join("corrupt.sqlite3");
    std::fs::write(&broken, b"corrupt").unwrap();
    assert!(
        Store::open(&broken)
            .err()
            .unwrap()
            .to_string()
            .contains("cloud139 clean")
    );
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
