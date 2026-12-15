//! 中国移动个人云盘的 Rust 客户端，支持 `personal_new` 存储类型。
//!
//! ## 快速开始
//!
//! 使用 [`Config::load_from_path`] 读取已有的 TOML 配置，
//! 或用 [`auth::login`] 验证 Token 并取得配置。异步接口在 Tokio 运行时中调用。
//! 此示例使用 Tokio 的 `macros` 和 `rt` 特性。
//!
//! ```no_run
//! use cloud139::{Cloud139, Config};
//! use std::path::Path;
//!
//! #[tokio::main(flavor = "current_thread")]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let config = Config::load_from_path(Path::new("cloud139.toml"))?;
//!     let cloud = Cloud139::new(config)?;
//!     let result = cloud.list("/").await?;
//!     for item in result.items {
//!         println!("{}", item.name);
//!     }
//!     Ok(())
//! }
//! ```
//!
//! ## 常用接口
//!
//! - [`Cloud139`] 提供文件及目录操作，复用 HTTP 连接和传输进度工厂。云端路径以 `/` 分隔，根目录为 `/`。
//! - [`sync`] 提供本地与云端之间的单向同步，可先查看计划再执行。
//! - [`auth::refresh_token_if_due`] 在接近过期时取得新配置，由调用方通过 [`Config::save_to`] 写回。
//! - [`progress`] 定义调用方可实现的传输进度接口。

#![warn(unreachable_pub)]

mod client;
pub mod config;
pub mod error;
mod instance;
mod models;
pub mod progress;
mod protocol;
mod services;
mod utils;

pub use client::auth;
pub use config::Config;
pub use error::{ClientError, ConfigError, UploadFailure, UploadIncomplete};
pub use instance::{Cloud139, ConflictOptions, OpenedFile, RemoveOptions, UploadOptions};
pub use models::file_item::{EntryKind, FileItem};
pub use services::download::DownloadOptions;
pub use services::list::{ListOptions, ListResult};
pub use services::sync;

pub(crate) use utils::logger::{debug, error, info, step, success, warn};

#[cfg(test)]
mod tests;
