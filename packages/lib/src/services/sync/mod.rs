//! 本地与个人云之间的文件同步。
//!
//! 两种调用方式都用 [`SyncRequest::new`] 校验源、目标和同步选项。
//! 以下示例中的 `drive` 由 [`Cloud139::personal`](crate::Cloud139::personal) 返回。
//! 两个示例都将本地 `./photos` 递归同步到已有的云端目录 `/backup`。
//! 交换两个端点即可从云端同步到本地。
//!
//! ## 一站式同步
//!
//! 无需确认时，调用 [`PersonalDrive::sync`](crate::PersonalDrive::sync) 一次完成扫描、差异计算和执行。
//! 部分文件失败时仍可返回 `Ok`，两种调用方式都应检查 [`SyncOutcome::failed`] 或 [`SyncOutcome::is_success`]。
//!
//! ```no_run
//! use cloud139::{ClientError, PersonalDrive};
//! use cloud139::sync::{SyncEndpoint, SyncOptions, SyncOutcome, SyncRequest};
//!
//! async fn sync_photos(drive: PersonalDrive<'_>) -> Result<SyncOutcome, ClientError> {
//!     let request = SyncRequest::new(
//!         SyncEndpoint::Local("./photos".into()),
//!         SyncEndpoint::Cloud("/backup".into()),
//!         SyncOptions::default().with_recursive(true),
//!     )?;
//!     let outcome = drive.sync(request).await?;
//!     if !outcome.is_success() {
//!         eprintln!("同步未完成，{} 个操作失败", outcome.failed());
//!     }
//!     Ok(outcome)
//! }
//! ```
//!
//! ## 分阶段同步
//!
//! 需要用户确认时，先调用 [`PersonalDrive::plan_sync`](crate::PersonalDrive::plan_sync) 扫描两端。
//! [`SyncPlan::preview_report`] 借用计划生成文件明细，不会传输或删除文件。
//! 确认后调用同一计划的 [`SyncPlan::execute`]，无需再次扫描。示例用 `Ok(None)` 表示用户取消。
//!
//! ```no_run
//! use cloud139::{ClientError, PersonalDrive};
//! use cloud139::sync::{SyncEndpoint, SyncOptions, SyncOutcome, SyncReport, SyncRequest};
//!
//! async fn confirm_sync(
//!     drive: PersonalDrive<'_>,
//!     confirm: impl FnOnce(&SyncReport) -> bool,
//! ) -> Result<Option<SyncOutcome>, ClientError> {
//!     let request = SyncRequest::new(
//!         SyncEndpoint::Local("./photos".into()),
//!         SyncEndpoint::Cloud("/backup".into()),
//!         SyncOptions::default().with_recursive(true),
//!     )?;
//!     let plan = drive.plan_sync(request).await?;
//!     if !confirm(&plan.preview_report()) {
//!         return Ok(None);
//!     }
//!     let outcome = plan.execute().await?;
//!     Ok(Some(outcome))
//! }
//! ```
//!
//! 大目录可用 [`SyncPlan::preview_actions`] 逐项展示，避免复制所有路径。
//! 如需在执行结果中保留路径明细，生成计划时使用
//! [`PersonalDrive::plan_sync_with_options`](crate::PersonalDrive::plan_sync_with_options)
//! 和 [`SyncPlanOptions::with_path_details`]。
//!
//! **仅预览**时可设置 [`with_dry_run(true)`](SyncOptions::with_dry_run)。此时即使调用 `sync()` 或
//! `execute()` 也不会写入文件。若要确认后执行，请像上例一样保留默认值 `false`。

pub(crate) mod diff;
pub(crate) mod executor;
mod local;
pub(crate) mod paths;
pub(crate) mod plan;
pub(crate) mod publish;
mod remote;
pub(crate) mod report;
pub(crate) mod scan;
mod verify;

pub use crate::models::sync_item::{ChangeKind, SyncAction, SyncEndpoint, SyncSummary, SyncTarget};
pub use executor::MAX_JOBS;
pub use plan::{SyncOptions, SyncOutcome, SyncPlan, SyncPlanOptions, SyncRequest};
pub use report::{FileOperation, SyncFailure, SyncFileChange, SyncReport};
