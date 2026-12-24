use crate::ConfigError;
use crate::config::file::{ConfigVersion, read_open_version};
use fs2::FileExt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub(in crate::config) struct ConfigLock {
    file: File,
}

impl ConfigLock {
    pub(in crate::config) fn acquire(path: &Path) -> Result<Self, ConfigError> {
        // 另一个写入者可能在 open 与 flock 之间原子替换配置。
        // 有界重试，避免一直追逐被外部程序反复替换的文件。
        for _ in 0..16 {
            let file = OpenOptions::new().read(true).write(true).open(path)?;
            if let Some(lock) = Self::acquire_open_file(path, file)? {
                return Ok(lock);
            }
        }
        Err(ConfigError::Busy)
    }

    fn acquire_open_file(path: &Path, file: File) -> Result<Option<Self>, ConfigError> {
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "配置路径不是普通文件").into());
        }
        let result = FileExt::try_lock_exclusive(&file);
        let lock = Self { file };
        // 即使旧文件仍忙，也应重新打开当前路径，而不是使用过期的 inode。
        if !lock.is_current(path)? {
            return Ok(None);
        }
        match result {
            Ok(()) => Ok(Some(lock)),
            Err(err) if err.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                Err(ConfigError::Busy)
            }
            Err(err) => Err(err.into()),
        }
    }

    fn is_current(&self, path: &Path) -> Result<bool, ConfigError> {
        let current = fs::metadata(path)?;
        let locked = self.file.metadata()?;
        Ok(current.dev() == locked.dev() && current.ino() == locked.ino())
    }

    pub(in crate::config) fn read_version(
        &mut self,
        path: &Path,
    ) -> Result<ConfigVersion, ConfigError> {
        if !self.is_current(path)? {
            return Err(ConfigError::Changed);
        }
        // 通过持锁句柄读取，也兼容会强制执行文件锁的文件系统。
        self.file.rewind()?;
        let version = read_open_version(&mut self.file)?;
        if !self.is_current(path)? {
            return Err(ConfigError::Changed);
        }
        Ok(version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    use crate::config::store::save_config;

    #[test]
    fn symlink_and_target_share_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let alias = dir.path().join("alias.toml");
        save_config(&Config::default(), &path, None).unwrap();
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        let _lock = ConfigLock::acquire(&path).unwrap();
        assert!(matches!(
            ConfigLock::acquire(&alias),
            Err(ConfigError::Busy)
        ));
    }

    #[test]
    fn rejects_stale_open_file_after_atomic_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "old").unwrap();
        let stale = File::open(&path).unwrap();
        let old_lock = ConfigLock::acquire(&path).unwrap();
        let replacement = dir.path().join("replacement");
        fs::write(&replacement, "new").unwrap();
        fs::rename(replacement, &path).unwrap();
        // 即使旧 inode 仍被锁住，也不能将它误认为当前配置。
        assert!(
            ConfigLock::acquire_open_file(&path, stale)
                .unwrap()
                .is_none()
        );
        let mut current = ConfigLock::acquire(&path).unwrap();
        assert!(
            matches!(current.read_version(&path).unwrap(), ConfigVersion::Existing { content, .. } if content == b"new")
        );
        drop(old_lock);
        assert!(matches!(ConfigLock::acquire(&path), Err(ConfigError::Busy)));
    }

    #[test]
    fn rejects_replaced_file_even_when_contents_are_identical() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "same").unwrap();
        let mut lock = ConfigLock::acquire(&path).unwrap();
        let replacement = dir.path().join("replacement");
        fs::write(&replacement, "same").unwrap();
        fs::rename(replacement, &path).unwrap();
        assert!(matches!(
            lock.read_version(&path),
            Err(ConfigError::Changed)
        ));
    }
}
