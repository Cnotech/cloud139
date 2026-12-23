//! 跨进程配置锁，不创建磁盘锁文件。

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

// 配置读写通过同一入口使用当前平台的锁实现。
#[cfg(unix)]
pub(super) use unix::ConfigLock;
#[cfg(windows)]
pub(super) use windows::ConfigLock;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::error::ConfigWriteError;
    use crate::config::store::save_config;
    use cloud139::config::Config;
    use std::fs;

    #[test]
    fn lock_holder_child() {
        let Some(path) = std::env::var_os("CLOUD139_TEST_LOCK_PATH") else {
            return;
        };
        let path = std::path::PathBuf::from(path);
        let _lock = ConfigLock::acquire(&path).unwrap();
        fs::write(path.with_extension("ready"), "ready").unwrap();
        std::thread::sleep(std::time::Duration::from_secs(30));
    }

    #[test]
    fn lock_is_cross_process_and_released_after_crash() {
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        save_config(&Config::default(), &path).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "config::lock::tests::lock_holder_child"])
            .env("CLOUD139_TEST_LOCK_PATH", &path)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while !path.with_extension("ready").exists() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let ready = path.with_extension("ready").exists();
        let result = ConfigLock::acquire(&path);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(ready, "child did not acquire the config lock");
        assert!(matches!(result, Err(ConfigWriteError::Busy)));
        assert!(ConfigLock::acquire(&path).is_ok());
    }

    #[test]
    fn locks_are_per_config_and_release_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.toml");
        let second = dir.path().join("second.toml");
        save_config(&Config::default(), &first).unwrap();
        save_config(&Config::default(), &second).unwrap();
        let first_lock = ConfigLock::acquire(&first).unwrap();
        assert!(matches!(
            ConfigLock::acquire(&first),
            Err(ConfigWriteError::Busy)
        ));
        let second_lock = ConfigLock::acquire(&second).unwrap();
        drop(first_lock);
        assert!(ConfigLock::acquire(&first).is_ok());
        drop(second_lock);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
