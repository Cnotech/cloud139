#[cfg(unix)]
mod unix;
#[cfg(all(unix, test))]
pub(in crate::config) use unix::fail_next_directory_sync_for_test;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub(super) use self::windows::canonicalize;
#[cfg(windows)]
use self::windows::open_config;
use crate::config::Config;
use crate::error::ConfigError;
use crate::utils::path::local_parent_directory;
use std::fs;
#[cfg(unix)]
pub(super) use std::fs::canonicalize;

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

impl Config {
    /// 从指定 TOML 文件读取配置。
    pub fn load_from_path(path: &Path) -> Result<Self, ConfigError> {
        Self::load_from_candidates(&[path.to_owned()]).map(|(config, _)| config)
    }

    /// 按顺序读取首个存在的候选 TOML 文件，并返回配置和规范化后的文件路径。
    ///
    /// 遇到文件缺失时继续查找，遇到其他读取错误或 TOML 解析错误时立即返回。
    pub fn load_from_candidates(candidates: &[PathBuf]) -> Result<(Self, PathBuf), ConfigError> {
        for path in candidates {
            let path = match canonicalize(path) {
                Ok(path) => path,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => return Err(err.into()),
            };
            let content = read_config(&path)?;
            return Ok((Self::from_toml(&content)?, path));
        }
        Err(ConfigError::NotFound)
    }

    /// 原子替换调用方指定的 TOML 文件。并发的读改写由调用方协调。
    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        save_atomically(self, &prepare_save_path(path)?, true).map(|_| ())
    }
}

/// 解析符号链接并为独占写入准备规范路径。
pub(super) fn prepare_save_path(path: &Path) -> Result<PathBuf, ConfigError> {
    // 保留已有符号链接的语义，并让相对路径和符号链接共享同一把锁。
    match canonicalize(path) {
        Ok(path) => return Ok(path),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    let parent = local_parent_directory(path);
    fs::create_dir_all(parent)?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "配置路径缺少文件名"))?;
    Ok(canonicalize(parent)?.join(name))
}

/// 读取配置文件原文。
pub(super) fn read_config(path: &Path) -> io::Result<String> {
    let ConfigVersion::Existing { content, .. } = read_version(path)? else {
        return Err(io::ErrorKind::NotFound.into());
    };
    String::from_utf8(content)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.utf8_error()))
}

/// 文件版本只在内存中参与比较，禁止输出凭据原文。
#[derive(PartialEq, Eq)]
pub(in crate::config) enum ConfigVersion {
    Missing,
    Existing {
        content: Vec<u8>,
        identity: (u64, u64),
    },
}

pub(in crate::config) fn read_version(path: &Path) -> io::Result<ConfigVersion> {
    #[cfg(unix)]
    let file = fs::File::open(path);
    #[cfg(windows)]
    let file = open_config(path);
    match file {
        Ok(mut file) => read_open_version(&mut file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(ConfigVersion::Missing),
        Err(error) => Err(error),
    }
}

pub(in crate::config) fn read_open_version(file: &mut fs::File) -> io::Result<ConfigVersion> {
    let identity = file_identity(file)?;
    let mut content = Vec::new();
    file.read_to_end(&mut content)?;
    Ok(ConfigVersion::Existing { content, identity })
}

#[cfg(unix)]
fn file_identity(file: &fs::File) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "配置路径不是普通文件",
        ));
    }
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
use crate::utils::file_version::windows_file_id as file_identity;

/// 在准备好的路径上原子写入配置，按需拒绝覆盖。
pub(super) fn save_atomically(
    config: &Config,
    path: &Path,
    overwrite: bool,
) -> Result<ConfigVersion, ConfigError> {
    let content =
        toml::to_string_pretty(config).map_err(|err| ConfigError::TomlSer(Box::new(err)))?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "配置路径缺少父目录"))?;
    // NamedTempFile 默认以 0600 创建，凭据从未以更宽权限暴露。
    let mut temp = tempfile::Builder::new()
        .prefix(".cloud139-config-")
        .tempfile_in(parent)?;
    #[cfg(unix)]
    unix::restrict_permissions(temp.as_file())?;
    temp.write_all(content.as_bytes())?;
    temp.as_file().sync_all()?;
    let identity = file_identity(temp.as_file())?;
    #[cfg(unix)]
    unix::persist(temp, path, parent, overwrite)?;
    #[cfg(windows)]
    windows::persist(temp, path, overwrite)?;
    Ok(ConfigVersion::Existing {
        content: content.into_bytes(),
        identity,
    })
}
