//! 本地与个人云之间的文件同步。
//!
//! ## 默认行为
//!
//! 默认只扫描当前层，并发 4，不清理、不校验、不模拟。云端根目录须已存在。
//! 启用递归才处理子目录。排除模式使用相对路径，`*` 不跨层，`**` 可跨层。
//! 本地单文件上传不能清理目标端。普通上传按同路径同大小跳过，等长内容改变也会跳过。
//! 下载比较大小和修改时间。大小相同时，时间差在 2 秒内或双方都缺时间则跳过，
//! 仅一方缺时间会下载。执行前发现本地目标出现或版本改变时保留现有内容。
//!
//! 校验仅用于上传，需设置 `with_jobs(1)`。校验加清理至少需要一个源文件，且仅清理文件。
//! 同名文件和目录默认冲突，清理选项不授予替换权限。只有递归上传显式启用
//! [SyncOptions::with_replace_directories] 才会将已完整扫描并复核的目录及子项移入回收站。
//! 被保护或排除的子项会阻止替换。预览时可用 [SyncPlan::replacement_descendants] 查看受影响子项。
//!
//! [SyncPlan::raw_actions] 包含可能被取消的清理。展示确认页用 [SyncPlan::preview_actions]
//! 或 [SyncPlan::preview_report]。后者和正式结果都使用 [SyncOutcome]。发现冲突时停止清理，
//! 仍可执行无冲突的传输。传输失败保留已完成的写入，停止清理。若预览后源或目标已变化，
//! 放弃旧计划，重新扫描并确认。计划不是跨文件系统事务。
//!
//! ## 调用方式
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
//! [`SyncPlan::preview_report`] 借用计划生成文件和目录明细，不会传输或删除文件。
//! 确认后调用同一计划的 [`SyncPlan::execute`]，无需再次扫描。示例用 `Ok(None)` 表示用户取消。
//!
//! ```no_run
//! use cloud139::{ClientError, PersonalDrive};
//! use cloud139::sync::{SyncEndpoint, SyncOptions, SyncOutcome, SyncRequest};
//!
//! async fn confirm_sync(
//!     drive: PersonalDrive<'_>,
//!     confirm: impl FnOnce(&SyncOutcome) -> bool,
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
//! 需要逐项处理时，先检查失败列表。关闭路径明细不会影响计数或失败信息。
//!
//! ```no_run
//! # async fn run(drive: cloud139::PersonalDrive<'_>, request: cloud139::sync::SyncRequest) -> Result<(), cloud139::ClientError> {
//! use cloud139::sync::SyncPlanOptions;
//! let options = SyncPlanOptions::default().with_path_details(true);
//! let plan = drive.plan_sync_with_options(request, options).await?;
//! let preview = plan.preview_report();
//! if !preview.is_success() || preview.replaced_dirs > 0 {
//!     return Ok(()); // 留给调用方处理冲突或确认整棵目录的替换。
//! }
//! let outcome = plan.execute().await?;
//! for change in &outcome.changes {
//!     println!("{:?} {}", change.action, change.path);
//! }
//! for failure in &outcome.failures {
//!     eprintln!("{} {:?} 重试 {} 次", failure.path, failure.kind, failure.retries);
//! }
//! # Ok(()) }
//! ```
//!
//! 大目录可用 [`SyncPlan::preview_actions`] 逐项展示，避免复制所有路径。
//! 如需在执行结果中保留路径明细，生成计划时使用
//! [`PersonalDrive::plan_sync_with_options`](crate::PersonalDrive::plan_sync_with_options)
//! 和 [`SyncPlanOptions::with_path_details`]。
//!
//! **仅预览**时可设置 [`with_dry_run(true)`](SyncOptions::with_dry_run)。此时即使调用 `sync()` 或
//! `execute()` 也不会写入文件。若要确认后执行，请像上例一样保留默认值 `false`。

mod confirmation;
pub(crate) mod diff;
pub(crate) mod executor;
mod local;
pub(crate) mod paths;
pub(crate) mod plan;
pub(crate) mod publish;
mod readiness;
mod remote;
pub(crate) mod report;
pub(crate) mod scan;
mod stability;
mod verify;
pub use stability::LocalStamp;

pub use crate::models::sync_item::{ChangeKind, SyncAction, SyncEndpoint, SyncTarget};
pub use executor::MAX_JOBS;
pub use plan::{SyncOptions, SyncPlan, SyncPlanOptions, SyncRequest};
pub use report::{SyncChange, SyncFailure, SyncOperation, SyncOutcome};
