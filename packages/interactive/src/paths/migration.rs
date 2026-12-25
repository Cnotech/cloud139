use super::{private_dir, try_lock};
use anyhow::{Context, Result, ensure};
use std::{fs, io, path::Path};

// 旧目录不存在时不创建它，也不能把损坏的链接误判为首次启动。
fn existing_dir(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) => {
            ensure!(
                meta.is_dir(),
                "旧版服务路径不是目录或为符号链接，请检查 {}",
                cloud139::display_native_path(path)
            );
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(
                    meta.file_attributes() & 0x400 == 0,
                    "服务目录不能是重解析点"
                );
            }
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn migrate(root: &Path, key: &str, instance: &Path) -> Result<()> {
    let run = root.join("run").join(key);
    let state = root.join("state").join(key);
    let has_run = existing_dir(&root.join("run"))? && existing_dir(&run)?;
    let has_state = existing_dir(&root.join("state"))? && existing_dir(&state)?;
    if !has_run && !has_state {
        return Ok(());
    }

    // 旧版自动入口持有启动锁直到服务就绪，显式服务只持有实例锁。
    private_dir(&run)?;
    let busy = "旧版服务正在启动或运行，请先停止该服务后重试";
    let startup = try_lock(&run, "startup.lock")?.context(busy)?;
    let owner = try_lock(&run, "instance.lock")?.context(busy)?;
    if existing_dir(&state)? {
        private_dir(&state)?;
        ensure!(
            !existing_dir(instance)?,
            "新旧实例目录同时存在，请检查 {} 和 {}，未合并任务数据",
            cloud139::display_native_path(&state),
            cloud139::display_native_path(instance)
        );
        // 整体重命名，确保异常退出后未合并的 WAL、共享内存和备份随主库一起迁移。
        fs::rename(&state, instance).context("无法迁移旧版任务目录")?;
    }
    // 仅清理本实例的已知运行文件，保留其他配置和用户放入的文件。
    for name in ["discovery.json", "instance.lock", "startup.lock"] {
        let _ = fs::remove_file(run.join(name));
    }
    drop((owner, startup));
    let _ = fs::remove_dir(&run);
    let _ = fs::remove_dir(root.join("run"));
    let _ = fs::remove_dir(root.join("state"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{paths::Paths, store::Store};

    fn prepare(root: &Path) -> Result<Paths> {
        Paths::prepare(root, root.join("config.toml"), "key")
    }

    #[test]
    fn migrates_uncheckpointed_queue_and_preserves_other_instances() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let run = root.join("run/key");
        let state = root.join("state/key");
        private_dir(&run)?;
        private_dir(&state)?;
        fs::write(run.join("discovery.json"), b"stale")?;
        fs::write(state.join("tasks.sqlite3.v0.backup"), b"backup")?;
        private_dir(&root.join("state/other"))?;
        fs::write(root.join("state/other/tasks.sqlite3"), b"other")?;

        // 在无写入的时刻复制测试库，模拟上次异常退出时尚未合并的事务。
        let db = Store::open(&root.join("tasks.sqlite3"))?;
        db.write(|tx| {
            tx.execute("UPDATE service_settings SET parallelism=11", [])?;
            Ok(())
        })?;
        for name in ["tasks.sqlite3", "tasks.sqlite3-wal"] {
            fs::copy(root.join(name), state.join(name))?;
        }
        drop(db);
        // 不复制使用中的共享内存锁区，恢复时由 SQLite 从 WAL 重建索引。
        fs::write(state.join("tasks.sqlite3-shm"), [])?;

        let paths = prepare(root)?;
        assert_eq!(paths.instance, root.join("instances/key"));
        assert!(!run.exists() && !state.exists());
        assert!(!paths.instance.join("discovery.json").exists());
        for name in ["tasks.sqlite3", "tasks.sqlite3-wal", "tasks.sqlite3-shm"] {
            assert!(paths.instance.join(name).is_file());
        }
        assert_eq!(
            fs::read(paths.instance.join("tasks.sqlite3.v0.backup"))?,
            b"backup"
        );
        assert_eq!(fs::read(root.join("state/other/tasks.sqlite3"))?, b"other");
        let reopened = prepare(root)?;
        assert_eq!(
            Store::open(&reopened.instance.join("tasks.sqlite3"))?.parallelism()?,
            11
        );
        Ok(())
    }

    #[test]
    fn refuses_to_move_live_or_conflicting_instances() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let run = root.join("run/key");
        let state = root.join("state/key");
        private_dir(&run)?;
        private_dir(&state)?;
        fs::write(state.join("tasks.sqlite3"), b"old")?;
        fs::write(run.join("discovery.json"), b"live")?;
        for name in ["startup.lock", "instance.lock"] {
            let _lock = try_lock(&run, name)?.unwrap();
            assert!(prepare(root).is_err());
            assert!(!root.join("instances/key").exists());
            assert_eq!(fs::read(run.join("discovery.json"))?, b"live");
        }
        let new = root.join("instances/key");
        private_dir(&new)?;
        fs::write(new.join("tasks.sqlite3"), b"new")?;
        assert!(prepare(root).is_err());
        assert_eq!(fs::read(state.join("tasks.sqlite3"))?, b"old");
        assert_eq!(fs::read(new.join("tasks.sqlite3"))?, b"new");
        Ok(())
    }

    #[test]
    fn handles_partial_legacy_directories_without_removing_user_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let state = root.join("state/key");
        private_dir(&state)?;
        fs::write(state.join("tasks.sqlite3"), b"queue")?;
        let paths = prepare(root)?;
        assert_eq!(fs::read(paths.instance.join("tasks.sqlite3"))?, b"queue");
        assert!(!root.join("run").exists());

        let run = root.join("run/key");
        private_dir(&run)?;
        fs::write(run.join("discovery.json"), b"stale")?;
        fs::write(run.join("notes"), b"user")?;
        prepare(root)?;
        assert!(!run.join("discovery.json").exists());
        assert_eq!(fs::read(run.join("notes"))?, b"user");
        assert_eq!(fs::read(paths.instance.join("tasks.sqlite3"))?, b"queue");
        Ok(())
    }

    #[test]
    fn fresh_instance_protects_new_and_legacy_paths() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let paths = prepare(root)?;
        assert_eq!(fs::read_dir(root)?.count(), 1);
        let guard = paths.guard(None)?;
        for path in [
            "instances/key/discovery.json",
            "instances/other/tasks.sqlite3",
            "run/other",
            "state/other",
        ] {
            assert!(guard.check(&root.join(path), false).is_err());
        }
        assert!(guard.check(root, true).is_err());
        Ok(())
    }
}
