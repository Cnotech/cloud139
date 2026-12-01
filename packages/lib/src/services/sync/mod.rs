//! 本地与个人云之间的文件同步。
//!
//! 用 [`SyncRequest::new`] 校验端点和选项，再通过 [`crate::Cloud139::plan_sync`]
//! 查看计划或用 [`crate::Cloud139::sync`] 直接执行。

pub(crate) mod diff;
pub(crate) mod executor;
pub(crate) mod paths;
pub(crate) mod plan;
mod publish;
mod remote;
pub(crate) mod report;
pub(crate) mod scan;
mod verify;

pub use crate::models::sync_item::{ChangeKind, SyncAction, SyncEndpoint, SyncSummary, SyncTarget};
pub use executor::MAX_JOBS;
pub use plan::{SyncOptions, SyncOutcome, SyncPlan, SyncPlanOptions, SyncRequest};
pub use report::{FileOperation, SyncFailure, SyncFileChange, SyncReport, format_action_line};
