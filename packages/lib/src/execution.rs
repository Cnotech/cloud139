use crate::ClientError;
use serde::{Deserialize, Serialize};
use std::{future::Future, sync::Arc};

/// 不包含凭据或签名地址的逐步执行记录。
#[allow(missing_docs)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Step {
    /// 创建目录。
    Mkdir { parent: String, name: String },
    /// 改名。
    Rename { id: String, name: String },
    /// 批量操作。
    Batch {
        operation: String,
        sources: Vec<String>,
        target: Option<String>,
    },
    /// 创建上传。
    Upload {
        parent: String,
        name: String,
        size: u64,
        sha256: String,
    },
    /// 完成上传。
    CompleteUpload {
        parent: String,
        id: String,
        size: u64,
        sha256: String,
    },
    /// 发布已完成的下载临时文件。
    Publish {
        path: std::path::PathBuf,
        temporary: std::path::PathBuf,
        sha256: String,
    },
}

/// 已返回的写入凭据。
#[allow(missing_docs)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Receipt {
    /// 写入明确完成。
    Done,
    /// 返回新建对象 ID。
    Object(String),
    /// 创建上传返回的对象 ID，以及是否已经完成。
    Upload { id: String, completed: bool },
    /// 批量任务标识，必须先保存才能轮询。
    Batch(String),
    /// 按请求顺序列出的逐项结果。
    BatchResults(Vec<BatchItem>),
}

/// 单个批量源条目的结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum BatchItem {
    /// 明确完成。
    Done,
    /// 明确失败。
    Failed,
    /// 返回证据不足或相互矛盾。
    Unknown,
}

/// 服务执行边界。回调返回错误时立即停止向后执行。
#[derive(Debug, Clone)]
pub enum Event {
    /// 读取或分片之间的控制检查。
    Check,
    /// 此事件成功返回后，才允许尝试可见写入。
    Intent(Step),
    /// 立即保存服务端结果。
    Receipt(Receipt),
}

type Callback = dyn Fn(Event) -> Result<(), ClientError> + Send + Sync;
tokio::task_local! { static CALLBACK: Arc<Callback>; }

/// 在此 Future 内为库写入和安全停点绑定回调。普通调用不需要此回调。
pub async fn scope<F: Future>(
    callback: impl Fn(Event) -> Result<(), ClientError> + Send + Sync + 'static,
    operation: F,
) -> F::Output {
    CALLBACK.scope(Arc::new(callback), operation).await
}

pub(crate) fn managed() -> bool {
    CALLBACK.try_with(|_| ()).is_ok()
}

pub(crate) fn emit(event: Event) -> Result<(), ClientError> {
    CALLBACK
        .try_with(|callback| callback(event))
        .unwrap_or(Ok(()))
}

/// 交互同步中发起目录请求的阶段，仅用于诊断。
#[derive(Clone, Copy)]
pub enum SyncPhase {
    /// 生成计划。
    Scan,
    /// 执行及前置复核。
    Execute,
    /// 确认同步基线。
    Confirm,
}

tokio::task_local! {
    pub(crate) static SYNC_PHASE: (SyncPhase, bool);
}

/// 为当前任务内的列表请求标记同步阶段和方向，不混入并发的其他会话。
pub async fn trace_sync<F: Future>(phase: SyncPhase, upload: bool, operation: F) -> F::Output {
    SYNC_PHASE.scope((phase, upload), operation).await
}
