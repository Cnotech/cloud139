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
//!     let client = Cloud139::new(config)?;
//!     let cloud = client.personal();
//!     let result = cloud.list("/").await?;
//!     for item in result.items {
//!         println!("{}", item.name);
//!     }
//!     Ok(())
//! }
//! ```
//!
//! ## 定位文件和目录
//!
//! 普通字符串表示路径，原始 ID 用 [`EntryRef::Id`] 指定，也可以直接传入 [`Entry`] 的引用。
//! [`PersonalDrive::resolve_id`] 可单独解析路径，返回的字符串需要在同一账号下使用。
//!
//! ```no_run
//! # async fn example(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
//! use cloud139::EntryRef;
//! let entry = cloud.metadata("/docs/a.txt").await?;
//! let url = cloud.download_url(&entry).await?;
//! let stream = cloud.open_file(EntryRef::Id(&entry.id)).await?;
//! cloud.copy(&[(&entry).into(), "/docs/b.txt".into()], "/backup").await?;
//! # Ok(()) }
//! ```
//!
//! 打开文件、取直链、单文件下载和普通目录分页可直接使用 ID。需要完整路径或类型的操作
//! （元数据、递归遍历、递归下载、搜索范围、删除、改名、复制和移动）按 ID 从根目录逐页查找，
//! 大目录中优先传入已知路径。创建目录、上传目标和同步范围仍使用路径。
//!
//! ## 常用接口
//!
//! - [`Cloud139::personal`] 返回 [`PersonalDrive`]，个人云操作复用账号的 HTTP 连接和传输进度工厂。云端路径以 `/` 分隔，根目录为 `/`。
//! - [`Cloud139::quota`] 查询账号统一云空间的总容量、已用容量和剩余容量。
//! - [`PersonalDrive::list_pages`] 按需翻页。用 [`PersonalDrive::list_pages_with_options`] 自定义每页条目数和缩略图规格。
//! - 用 [`PersonalDrive::metadata`] 或列表获取 [`Entry`] 后，可直接传给 [`PersonalDrive::open_file`]。
//! - [`PersonalDrive::search`] 按名称搜索指定目录及子目录中的文件和目录。
//! - [`PersonalDrive::upload_stream`] 可上传已知长度和摘要的异步字节流。
//! - [`PersonalDrive::list_with_options`] 可通过 [`ThumbnailMode`] 请求临时缩略图地址。
//! - [`PersonalDrive::list_trash`] 分页查看回收站，可按条目标识还原或永久删除。
//! - [`PersonalDrive::download_url`] 只获取单个文件的下载直链，不读取文件内容。
//! - [`PersonalDrive::open_file`] 和 [`PersonalDrive::open_file_with_options`] 无需落盘即可读取文件或字节区间。
//! - [`PersonalDrive::sync`] 一站式完成单向同步，[`PersonalDrive::plan_sync`] 支持先预览再执行。两种调用示例见 [`sync`]。
//! - [`auth::QrLogin`] 支持扫码登录，返回校验后的配置，由调用方保存。
//! - [`auth::refresh_token_if_due`] 在接近过期时取得新配置，由调用方通过 [`Config::save_to`] 写回。
//! - [`progress`] 定义调用方可实现的传输进度接口。

#![warn(unreachable_pub, missing_docs, rustdoc::broken_intra_doc_links)]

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
pub use error::{
    ApiError, ClientError, ConfigError, ConfigParseError, UploadFailure, UploadIncomplete,
};
pub use instance::{
    Cloud139, Cloud139Builder, ConflictOptions, PersonalDrive, RemoveOptions, StorageQuota,
    UploadOptions,
};
pub use models::entry::{Entry, EntryKind, EntryRef, ThumbnailMode, Thumbnails};
pub use models::stream::{ByteRange, ContentRange, OpenFileOptions, OpenedFile};
pub use services::delete::PendingRemoval;
pub use services::download::DownloadOptions;
pub use services::list::{ListOptions, ListPages, ListPagesOptions, ListResult};
pub use services::search::{SearchEntry, SearchOptions, SearchPage};
pub use services::sync;
pub use services::trash::{TrashEntry, TrashListOptions, TrashPage};

pub(crate) use utils::logger::{debug, error, info, step, success, warn};

#[cfg(test)]
mod tests;
