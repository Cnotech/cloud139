//! 云端业务诊断和配置解析位置。操作错误见 [`crate::ClientError`] 和 [`crate::ConfigError`]。
pub(crate) mod client;
pub(crate) mod config;
pub(crate) mod upload;

pub use client::ApiError;
pub(crate) use client::{ClientError, invalid};
pub(crate) use config::ConfigError;
pub use config::ConfigParseError;
