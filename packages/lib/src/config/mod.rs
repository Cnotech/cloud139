//! 配置常量。账号配置和 TOML 文件读写见 [`crate::Config`]。

pub(crate) mod account;
mod file;
mod lock;
mod paths;
pub(crate) mod personal;
pub(crate) mod store;

pub(crate) use account::Config;

/// Token 续期阈值，以毫秒为单位，等于 7 天。
pub const TOKEN_REFRESH_THRESHOLD_MS: i64 = 7 * 24 * 60 * 60 * 1000;
