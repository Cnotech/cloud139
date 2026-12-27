use super::file::{ConfigVersion, read_version, save_atomically};
use super::lock::ConfigLock;
use super::paths;
use crate::auth::{RefreshOptions, refresh_token_if_due};
use crate::{ClientError, Config, ConfigError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// 配置及其读取版本。修改副本后通过同一路径的配置存储进行条件写回。
pub struct ConfigSnapshot {
    /// 本次读取的配置，可在写回前修改。
    pub config: Config,
    path: PathBuf,
    version: ConfigVersion,
}

/// 选择并管理一份账号配置文件。
///
/// 默认先看当前工作目录的 `cloud139rc.toml`，再看用户主目录下的
/// `.config/cloud139/cloud139rc.toml`。已有文件读取或解析失败时返回错误。
/// 均不存在时优先在用户目录创建。仅首次写入且尚未绑定路径时，无法新建用户配置可回退
/// 到工作目录，回退不会覆盖其他进程刚创建的文件。[Self::path]、读取或写入会固定路径。
/// 指定文件时使用 [Self::new]，不查其他候选位置。
///
/// ## 登录和首次保存
///
/// [crate::auth::parse_login_token] 只在本地解析，在线验证使用 [crate::auth::login]。
/// 扫码时把临时 URL 交给可信界面展示二维码，不要记录 URL 或凭据。扫码后仍需手机确认。
///
/// ```no_run
/// # async fn first_login(show_qr: impl FnOnce(&str)) -> Result<(), Box<dyn std::error::Error>> {
/// let login = cloud139::auth::QrLogin::start().await?;
/// show_qr(&login.url());
/// let config = login.wait(|| println!("已扫码，请在手机上确认")).await?;
/// cloud139::ConfigStore::default().create(&config)?;
/// # Ok(()) }
/// ```
///
/// [Self::create] 只新建。明确要替换已有配置时才调用 [Self::overwrite]。
/// 对已有配置做局部修改时，用同一存储读快照并按版本写回。
///
/// ```no_run
/// # fn update(store: &cloud139::ConfigStore) -> Result<(), cloud139::ConfigError> {
/// let mut snapshot = store.load_snapshot()?;
/// snapshot.config.custom_upload_part_size = 8 * 1024 * 1024;
/// store.save_if_unchanged(&snapshot)?;
/// # Ok(()) }
/// ```
///
/// 遇到 [ConfigError::Busy] 可稍后重试，[ConfigError::Changed] 需重新读取并合并修改。
/// [Self::refresh_if_due] 仅在需要续期时加锁、重读和检查版本，成功后原子写回并重新加载。
/// 凭据失效时按 [crate::ClientErrorKind::Authentication] 提示重新登录。
pub struct ConfigStore {
    candidates: Vec<PathBuf>,
    startup_error: Option<Arc<io::Error>>,
    use_defaults: bool,
    path: OnceLock<PathBuf>,
    selection: Mutex<()>,
}

impl Default for ConfigStore {
    fn default() -> Self {
        Self::from_paths(paths::candidates(), true)
    }
}

impl ConfigStore {
    /// 使用指定配置路径。相对路径以调用时的工作目录为基准。
    pub fn new(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref();
        Self::from_paths(std::path::absolute(path).map(|path| vec![path]), false)
    }

    fn from_paths(paths: io::Result<Vec<PathBuf>>, use_defaults: bool) -> Self {
        let (candidates, startup_error) = match paths {
            Ok(paths) => (paths, None),
            Err(error) => (Vec::new(), Some(Arc::new(error))),
        };
        Self {
            candidates,
            startup_error,
            use_defaults,
            path: OnceLock::new(),
            selection: Mutex::new(()),
        }
    }

    /// 按读取优先级返回候选路径。
    pub fn candidates(&self) -> &[PathBuf] {
        &self.candidates
    }

    /// 固定并返回配置文件的规范化路径。查询路径不创建任何文件。
    pub fn path(&self) -> Result<&Path, ConfigError> {
        if let Some(path) = self.path.get() {
            return Ok(path);
        }
        let _selection = self.selection.lock().unwrap();
        self.bind()
    }

    fn bind(&self) -> Result<&Path, ConfigError> {
        if let Some(path) = self.path.get() {
            return Ok(path);
        }
        let (path, _, _) = self.select()?;
        Ok(self.path.get_or_init(|| path))
    }

    fn select(&self) -> Result<(PathBuf, bool, bool), ConfigError> {
        if let Some(error) = &self.startup_error {
            return Err(io::Error::new(error.kind(), Arc::clone(error)).into());
        }
        let local = &self.candidates[0];
        for path in self.candidates() {
            match path.symlink_metadata() {
                Ok(_) => return Ok((paths::normalize(path)?, true, path != local)),
                Err(error) if missing(&error) => {}
                // 用户目录的父路径不是目录，无法在这个位置首次创建配置。
                Err(error) if path != local && error.kind() == io::ErrorKind::NotADirectory => {
                    return Ok((paths::normalize(local)?, false, false));
                }
                Err(error) => return Err(error.into()),
            }
        }
        let preferred = self.candidates.last().unwrap();
        match paths::normalize(preferred) {
            Err(error) if preferred != local && error.kind() == io::ErrorKind::NotADirectory => {
                Ok((paths::normalize(local)?, false, false))
            }
            result => Ok((result?, false, self.candidates.len() > 1)),
        }
    }

    /// 只读配置。需要修改后写回时请使用 [Self::load_snapshot]。
    pub fn load(&self) -> Result<Config, ConfigError> {
        Ok(self.load_snapshot()?.config)
    }

    /// 读取配置并将版本绑定到本次读取的副本。
    pub fn load_snapshot(&self) -> Result<ConfigSnapshot, ConfigError> {
        let path = self.path()?.to_owned();
        let version = read_version(&path)?;
        let ConfigVersion::Existing { content, .. } = &version else {
            return Err(ConfigError::NotFound);
        };
        Ok(ConfigSnapshot {
            config: parse_config(content)?,
            path,
            version,
        })
    }

    /// 仅当路径和版本均未变化时原子写回。再次编辑前请重新读取快照。
    pub fn save_if_unchanged(&self, snapshot: &ConfigSnapshot) -> Result<PathBuf, ConfigError> {
        if self.path()? != snapshot.path {
            return Err(ConfigError::Changed);
        }
        self.write(&snapshot.config, Some(&snapshot.version))
    }

    /// 仅创建新配置，已存在时返回 [ConfigError::Changed]。
    pub fn create(&self, config: &Config) -> Result<PathBuf, ConfigError> {
        self.write(config, Some(&ConfigVersion::Missing))
    }

    /// 原子创建或替换配置，不检查既有版本。用于明确授权覆盖的场景。
    pub fn overwrite(&self, config: &Config) -> Result<PathBuf, ConfigError> {
        self.write(config, None)
    }

    fn write(
        &self,
        config: &Config,
        expected: Option<&ConfigVersion>,
    ) -> Result<PathBuf, ConfigError> {
        let _selection = self.selection.lock().unwrap();
        let (path, exists, use_user_directory) = match self.path.get() {
            Some(path) => (path.clone(), true, false),
            None => self.select()?,
        };
        if self.use_defaults && !exists && !use_user_directory {
            crate::warn!(
                "无法使用用户配置目录，尝试保存到当前目录 {}",
                crate::display_native_path(&path)
            );
        }
        let result = save_config(config, &path, expected);
        let path = match result {
            Ok(_) => path,
            Err(ConfigError::Io(error))
                if self.path.get().is_none()
                    && !exists
                    && use_user_directory
                    && path.symlink_metadata().is_err_and(|error| missing(&error)) =>
            {
                let local = paths::normalize(&self.candidates[0])?;
                crate::warn!(
                    "无法新建用户配置 {}（{error}），尝试保存到当前目录 {}",
                    crate::display_native_path(&path),
                    crate::display_native_path(&local)
                );
                self.path.get_or_init(|| local.clone());
                // 首次保存回退期间不能覆盖由其他进程刚创建的本地配置。
                save_config(config, &local, Some(&ConfigVersion::Missing))?;
                local
            }
            Err(error) => {
                self.path.get_or_init(|| path);
                return Err(error);
            }
        };
        self.path.get_or_init(|| path.clone());
        Ok(path)
    }

    /// 按需续期，并返回重新校验后的配置。
    pub async fn refresh_if_due(&self) -> Result<Config, ClientError> {
        self.refresh_if_due_with_options(RefreshOptions::default())
            .await
    }

    /// 按需续期，允许指定受信的续期服务及请求超时。
    pub async fn refresh_if_due_with_options(
        &self,
        options: RefreshOptions<'_>,
    ) -> Result<Config, ClientError> {
        let config = self.load()?;
        config.require_personal()?;
        if !config.is_token_refresh_due() {
            return Ok(config);
        }

        let path = self.path()?;
        let mut lock = ConfigLock::acquire(path).map_err(config_missing)?;
        let original = lock.read_version(path).map_err(config_missing)?;
        let ConfigVersion::Existing { content, .. } = &original else {
            return Err(ConfigError::NotFound.into());
        };
        let config = parse_config(content)?;
        let Some(updated) = refresh_token_if_due(&config, options).await? else {
            return Ok(config);
        };
        if lock.read_version(path).map_err(config_changed)? != original {
            return Err(ConfigError::Changed.into());
        }
        save_atomically(&updated, path, true)?;
        drop(lock);
        let config = self.load()?;
        config.require_personal()?;
        crate::debug!("已将续期后的 Token 写回配置 path={}", path.display());
        Ok(config)
    }
}

fn parse_config(content: &[u8]) -> Result<Config, ConfigError> {
    let text = std::str::from_utf8(content)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Config::from_toml(text)
}

fn missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

fn config_missing(error: ConfigError) -> ConfigError {
    match error {
        ConfigError::Io(ref io) if missing(io) => ConfigError::NotFound,
        _ => error,
    }
}

fn config_changed(error: ConfigError) -> ConfigError {
    match config_missing(error) {
        ConfigError::NotFound => ConfigError::Changed,
        error => error,
    }
}

pub(super) fn save_config(
    config: &Config,
    path: &Path,
    expected: Option<&ConfigVersion>,
) -> Result<ConfigVersion, ConfigError> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "配置路径缺少父目录"))?;
    std::fs::create_dir_all(parent)?;
    for _ in 0..16 {
        let result = match ConfigLock::acquire(path) {
            Ok(mut lock) => {
                let current = lock.read_version(path)?;
                if expected.is_some_and(|expected| *expected != current) {
                    return Err(ConfigError::Changed);
                }
                save_atomically(config, path, current != ConfigVersion::Missing)
            }
            // Unix 用配置文件本身加锁，缺失时直接使用禁止覆盖的原子创建。
            Err(ConfigError::Io(ref error)) if missing(error) => {
                if expected.is_some_and(|expected| *expected != ConfigVersion::Missing) {
                    return Err(ConfigError::Changed);
                }
                save_atomically(config, path, false)
            }
            Err(error) => return Err(error),
        };
        match result {
            Err(ConfigError::Io(ref error)) if error.kind() == io::ErrorKind::AlreadyExists => {
                if expected.is_some() {
                    return Err(ConfigError::Changed);
                }
            }
            result => return result,
        }
    }
    Err(ConfigError::Busy)
}

#[cfg(test)]
mod tests;
