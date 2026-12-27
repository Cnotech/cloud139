//! 中国移动个人云盘的 Rust 客户端，支持 `personal_new` 存储类型。
//!
//! ## 快速开始
//!
//! 在使用 CLI 登录的同一账号下运行。依赖示例使用当前工作区的库路径。
//!
//! ```toml
//! [dependencies]
//! cloud139 = { path = "packages/lib" }
//! tokio = { version = "1", features = ["macros", "rt"] }
//! futures-util = "0.3"
//! ```
//!
//! ```no_run
//! use cloud139::{Cloud139, ConfigStore};
//!
//! #[tokio::main(flavor = "current_thread")]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let store = ConfigStore::default();
//!     let client = Cloud139::new(store.refresh_if_due().await?)?;
//!     let mut pages = client.personal().list_pages("/").await?;
//!     while let Some(items) = pages.next_page().await? {
//!         for entry in items {
//!             println!("{}", entry.name);
//!         }
//!     }
//!     Ok(())
//! }
//! ```
//!
//! [`PersonalDrive::list`] 默认只返回第一页至多 100 项，但为计算总数会读取全部分页。
//! 遍历大目录请用上面的游标，空页仍可能有下一页，只有 `None` 表示结束。
//! 请求失败后游标不会前进，可在同一游标上重试。无需续期写回时可只读加载。
//!
//! ```no_run
//! # fn example() -> Result<(), Box<dyn std::error::Error>> {
//! let store = cloud139::ConfigStore::default();
//! let client = cloud139::Cloud139::new(store.load()?)?;
//! # Ok(()) }
//! ```
//!
//! 客户端和克隆持有创建时的配置快照。长时间运行时按需再次调用
//! [`ConfigStore::refresh_if_due`] 并创建新客户端。配置选择、扫码登录和并发写入见 [ConfigStore]。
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
//! cloud.cp(&[(&entry).into(), "/docs/b.txt".into()], "/backup").await?;
//! # Ok(()) }
//! ```
//!
//! 打开文件、取直链、单文件下载和普通分页可直接按 ID 访问。元数据、递归操作、
//! 搜索范围及变更操作需要完整路径，只有 ID 时自动沿父目录逐级补全，不扫描全盘。
//! 可用 [PersonalDrive::locate_entry] 单独获取路径。已有路径和 ID 时建议传 [EntryRef::Located]
//! 或带路径的条目，省去父链查询。各操作的请求成本和身份复核规则见 [EntryRef]。
//!
//! ## 冲突与错误
//!
//! | 操作 | 默认冲突处理 | 可选策略 |
//! |---|---|---|
//! | 复制、移动、改名、流式上传 | 拒绝 | [ConflictPolicy::AllowFileConflict] 允许服务端处理同名文件，不保证覆盖 |
//! | 普通上传 | 拒绝 | 允许服务端分配新名称，或按 [upload::RemoteFileVersion] 条件替换单个文件 |
//! | 下载 | 拒绝 | 显式覆盖，或按 [download::FileVersion] 条件替换单个文件 |
//!
//! 允许同名文件不会授权目录替换。版本替换示例见 [PersonalDrive::upload_with_options]
//! 和 [PersonalDrive::download_with_options]。同步的目录替换权限独立设置，详见 [sync]。
//!
//! [ClientError::kind] 用于判断业务类别，路径、416 完整长度和逐文件上传失败见
//! [ClientError::detail]。可通过 [ClientError::retries]、[ClientError::http_status] 和
//! [ClientError::api_code] 读取诊断。出现 [ClientErrorKind::OutcomeUnknown] 先核实写入，
//! 不要仅凭 [ClientError::is_transient] 自动重放。受管回执示例见 [Cloud139::with_managed_execution]。
//!
//! ## 常用接口
//!
//! - [`Cloud139::personal`] 返回 [`PersonalDrive`]，个人云操作复用账号的 HTTP 连接和传输进度工厂。云端路径以 `/` 分隔，根目录为 `/`。
//! - [`Cloud139::quota`] 查询账号统一云空间的总容量、已用容量和剩余容量。
//! - [`PersonalDrive::list_pages`] 按需翻页。[`list::ListPages::next_page_with_info`] 同时返回可选目录路径和后续页标记，不额外统计总数。用 [`PersonalDrive::list_pages_with_options`] 自定义每页条目数和缩略图规格。
//! - 用 [`PersonalDrive::metadata`] 或列表获取 [`Entry`] 后，可直接传给 [`PersonalDrive::open_file`]。
//! - [`PersonalDrive::search`] 按名称搜索指定目录及子目录中的文件和目录。
//! - [`PersonalDrive::cp`] 和 [`PersonalDrive::mv`] 批量复制或移动条目，默认拒绝同名冲突。需要允许文件同名时，使用 [`PersonalDrive::cp_with_options`] 或 [`PersonalDrive::mv_with_options`] 并传入 [`ConflictPolicy::AllowFileConflict`]。
//! - [`PersonalDrive::upload`] 返回实际云端路径，[`PersonalDrive::download`] 返回实际本地路径。更多选项见 [`upload::UploadOptions`] 和 [`download::DownloadOptions`]。
//! - [`PersonalDrive::upload_stream`] 可上传已知长度和摘要的异步字节流。
//! - [`PersonalDrive::list_with_options`] 可通过 [`list::ThumbnailMode`] 请求临时缩略图地址。
//! - [`PersonalDrive::list_trash`] 分页查看回收站，可按条目标识还原或永久删除。
//! - [`PersonalDrive::download_url`] 只获取单个文件的下载直链，不读取文件内容。
//! - [`PersonalDrive::open_file`] 和 [`PersonalDrive::open_file_with_options`] 无需落盘即可读取文件或字节区间。
//! - [`PersonalDrive::sync`] 一站式完成单向同步，[`PersonalDrive::plan_sync`] 支持先预览再执行。两种调用示例见 [`sync`]。
//! - [`auth::QrLogin`] 支持扫码登录，返回校验后的配置，由调用方保存。
//! - [`auth::refresh_token_if_due`] 在接近过期时取得新配置，由调用方负责保存。使用配置文件时优先调用 [`ConfigStore::refresh_if_due`] 持锁续期并写回。
//! - [`progress`] 定义调用方可实现的传输进度接口。

#![warn(unreachable_pub, missing_docs, rustdoc::broken_intra_doc_links)]

mod client;
pub mod config;
pub mod error;
/// 写入意图、回执和安全停点。
pub mod execution;
mod instance;
mod models;
pub mod progress;
mod protocol;
mod services;
mod utils;

pub use client::auth;
pub use config::account::Config;
pub use config::store::{ConfigSnapshot, ConfigStore};
pub use error::{
    client::{ClientError, ClientErrorDetail, ClientErrorKind},
    config::ConfigError,
};
#[cfg(feature = "test-support")]
pub use instance::TestEndpoint;
pub use instance::{Cloud139, Cloud139Builder, PersonalDrive, StorageQuota};
pub use models::entry::{Entry, EntryKind, EntryRef, Thumbnails};
pub use services::conflict::ConflictPolicy;
pub use services::rename::RenameResult;
pub use services::sync;
pub use utils::file_version::cache::FileVersionCache;
pub use utils::path::{display_native_path, display_path};

/// 普通列表、游标翻页和缩略图请求。
pub mod list {
    pub use crate::models::entry::{ListOrder, ThumbnailMode};
    pub use crate::services::list::{
        ListOptions, ListPage, ListPages, ListPagesOptions, ListResult,
    };
}

/// 按名称搜索的选项和分页结果。
pub mod search {
    pub use crate::services::search::{SearchEntry, SearchOptions, SearchPage};
}

/// 上传选项和目录上传的失败明细。
pub mod upload {
    pub use crate::error::upload::{UploadFailure, UploadIncomplete};
    pub use crate::services::upload::{
        RemoteFileVersion, UploadConflict, UploadOptions, UploadedFile,
    };
}

/// 下载到本地、打开文件流和读取字节区间。
pub mod download {
    pub use crate::models::stream::{ByteRange, ContentRange, OpenFileOptions, OpenedFile};
    pub use crate::services::download::{DownloadConflict, DownloadOptions};
    pub use crate::utils::file_version::{FileIdentity, FileVersion};
}

/// 移入回收站的选项和待确认的操作。
pub mod remove {
    pub use crate::services::delete::{PendingRemoval, RemoveOptions};
}

/// 回收站条目、查询选项和分页结果。
pub mod trash {
    pub use crate::services::trash::{TrashEntry, TrashListOptions, TrashPage};
}

pub(crate) use utils::logger::{debug, error, info, step, success, warn};

#[cfg(test)]
mod tests;
