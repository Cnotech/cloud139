//! 配置常量。账号配置和 TOML 文件读写见 [`crate::Config`]。

pub(crate) mod account;
mod file;
pub(crate) mod personal;

pub(crate) use account::Config;

// CLI 持锁写回配置时使用这些文件操作。
#[doc(hidden)]
#[cfg(feature = "cli-support")]
pub mod cli_support {
    use super::{Config, file};
    use crate::ConfigError;
    use std::path::{Path, PathBuf};

    /// 解析供 CLI 加锁的配置路径。
    pub fn prepare_save_path(path: &Path) -> Result<PathBuf, ConfigError> {
        file::prepare_save_path(path)
    }
    /// 读取配置原文，供 CLI 比较并发修改。
    pub fn read_config(path: &Path) -> std::io::Result<String> {
        file::read_config(path)
    }
    /// CLI 持锁期间原子写回已解析的配置路径。
    pub fn save_atomically(
        config: &Config,
        path: &Path,
        overwrite: bool,
    ) -> Result<(), ConfigError> {
        file::save_atomically(config, path, overwrite)
    }
}

/// Token 续期阈值，以毫秒为单位，等于 7 天。
pub const TOKEN_REFRESH_THRESHOLD_MS: i64 = 7 * 24 * 60 * 60 * 1000;
