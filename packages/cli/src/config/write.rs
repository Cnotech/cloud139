use super::error::ConfigWriteError;
use super::lock::ConfigLock;
use super::paths::{global_config_path, local_config_path};
use cloud139::ClientError;
use cloud139::Config;
use cloud139::ConfigError;
use cloud139::auth::{RefreshOptions, refresh_token_if_due};
use cloud139::config::cli_support::{prepare_save_path, save_atomically};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) fn save_login_config(
    config: &Config,
    override_path: Option<&Path>,
) -> Result<PathBuf, ConfigWriteError> {
    if let Some(path) = override_path {
        save_config(config, path)?;
        return Ok(path.to_owned());
    }
    save_default_login_config(config, local_config_path(), global_config_path())
}

fn save_default_login_config(
    config: &Config,
    local: PathBuf,
    global: Option<PathBuf>,
) -> Result<PathBuf, ConfigWriteError> {
    // 已有配置更新失败时直接报错，避免在其他位置留下另一份凭据。
    match local.symlink_metadata() {
        Ok(_) => {
            save_config(config, &local)?;
            return Ok(local);
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    if let Some(global) = global {
        let existing = global.symlink_metadata().is_ok();
        match save_config(config, &global) {
            Ok(()) => return Ok(global),
            // 原子创建后同步目录也可能失败，此时不能再创建本地副本。
            Err(ConfigWriteError::File(ConfigError::Io(err)))
                if !existing && global.symlink_metadata().is_err() =>
            {
                crate::warn!(
                    "无法新建用户配置 {}（{err}），尝试保存到当前目录 {}",
                    global.display(),
                    local.display()
                );
            }
            Err(err) => return Err(err),
        }
    } else {
        crate::warn!("无法确定用户目录，尝试保存到当前目录 {}", local.display());
    }
    save_config(config, &local)?;
    Ok(local)
}

pub(crate) fn save_config(config: &Config, path: &Path) -> Result<(), ConfigWriteError> {
    let path = prepare_save_path(path)?;
    #[cfg(windows)]
    {
        let _lock = ConfigLock::acquire(&path)?;
        Ok(save_atomically(config, &path, true)?)
    }
    #[cfg(unix)]
    {
        for _ in 0..16 {
            match ConfigLock::acquire(&path) {
                Ok(_lock) => return Ok(save_atomically(config, &path, true)?),
                // 没有可供加锁的文件时，直接原子创建完整配置。
                // 另一个进程抢先创建成功则重新打开并加锁。
                Err(ConfigWriteError::File(ConfigError::Io(err)))
                    if err.kind() == io::ErrorKind::NotFound =>
                {
                    match save_atomically(config, &path, false) {
                        Err(ConfigError::Io(err)) if err.kind() == io::ErrorKind::AlreadyExists => {
                        }
                        result => return result.map_err(Into::into),
                    }
                }
                Err(err) => return Err(err),
            }
        }
        Err(ConfigWriteError::Busy)
    }
}

/// 锁覆盖读取、判断、网络续期和写回；Unix 校验被锁文件仍为当前配置，
/// Windows 使用与规范化配置路径对应的命名互斥量。
struct ConfigUpdate {
    config: Config,
    path: PathBuf,
    original: String,
    lock: ConfigLock,
}

impl ConfigUpdate {
    fn load(path: &Path) -> Result<Self, ConfigWriteError> {
        let mut lock = ConfigLock::acquire(path)?;
        let original = lock.read_to_string(path)?;
        let config = Config::from_toml(&original)?;
        Ok(Self {
            config,
            path: path.to_path_buf(),
            original,
            lock,
        })
    }

    fn save(mut self, config: &Config) -> Result<(), ConfigWriteError> {
        // 避免覆盖编辑器在网络续期期间对配置文件的修改。
        if self.lock.read_to_string(&self.path)? != self.original {
            return Err(ConfigWriteError::Changed);
        }
        Ok(save_atomically(config, &self.path, true)?)
    }
}

pub(crate) async fn refresh_saved_token(
    path: &Path,
    options: RefreshOptions<'_>,
) -> Result<(), ClientError> {
    // 锁内重新读取并判断，使同一份配置的续期请求串行执行。
    let update = match ConfigUpdate::load(path) {
        Ok(update) => update,
        Err(err) => {
            crate::warn!("自动续期跳过（继续使用现有 Token）: {err}");
            return Ok(());
        }
    };
    match refresh_token_if_due(&update.config, options).await {
        Ok(Some(config)) => {
            update
                .save(&config)
                .map_err(|err| ClientError::Other(format!("保存配置失败: {err}")))?;
            crate::debug!("已将续期后的 Token 写回配置 path={}", path.display());
        }
        Ok(None) => {}
        Err(ClientError::UnsupportedStorage) => return Err(ClientError::UnsupportedStorage),
        Err(err) => crate::warn!("自动续期失败（继续使用现有 Token）: {err}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn login_creates_and_updates_user_config_until_local_config_exists() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("cloud139rc.toml");
        let global = dir.path().join(".config/cloud139/cloud139rc.toml");
        let save = |account: &str| {
            let mut config = Config::default();
            config.account = account.into();
            save_default_login_config(&config, local.clone(), Some(global.clone())).unwrap()
        };
        assert_eq!(save("first"), global);
        assert_eq!(Config::load_from_path(&global).unwrap().account, "first");
        assert_eq!(save("second"), global);
        assert!(!local.exists());
        fs::write(&local, "旧配置").unwrap();
        assert_eq!(save("local"), local);
        assert_eq!(Config::load_from_path(&local).unwrap().account, "local");
        assert_eq!(Config::load_from_path(&global).unwrap().account, "second");
    }

    #[test]
    fn login_falls_back_when_home_is_unknown_or_creation_fails() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join(".config");
        fs::write(&blocked, "保留").unwrap();
        for global in [None, Some(blocked.join("cloud139/cloud139rc.toml"))] {
            let work = tempfile::tempdir().unwrap();
            let local = work.path().join("cloud139rc.toml");
            let mut config = Config::default();
            config.account = "local".into();
            let saved = save_default_login_config(&config, local.clone(), global).unwrap();
            assert_eq!(saved, local);
            assert_eq!(Config::load_from_path(&local).unwrap().account, "local");
        }
        assert_eq!(fs::read_to_string(blocked).unwrap(), "保留");
    }

    #[test]
    fn login_never_redirects_an_explicit_path_or_a_busy_update() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("cloud139rc.toml");
        let global = dir.path().join("home/cloud139rc.toml");
        let config = Config::default();
        assert_eq!(save_login_config(&config, Some(&global)).unwrap(), global);
        let original = fs::read(&global).unwrap();
        let _lock = ConfigLock::acquire(&global).unwrap();
        assert!(matches!(
            save_default_login_config(&config, local.clone(), Some(global.clone())),
            Err(ConfigWriteError::Busy)
        ));
        assert!(matches!(
            save_login_config(&config, Some(&global)),
            Err(ConfigWriteError::Busy)
        ));
        assert!(!local.exists());
        assert_eq!(fs::read(&global).unwrap(), original);
    }
}
