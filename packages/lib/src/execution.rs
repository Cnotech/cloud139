use crate::ClientError;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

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

/// 每个客户端独立保存执行策略，克隆和子任务沿用绑定，无需任务局部变量。
#[derive(Default, Clone)]
pub(crate) struct Execution(Option<Arc<Callback>>);

impl Execution {
    pub(crate) fn managed(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn emit(&self, event: Event) -> Result<(), ClientError> {
        match &self.0 {
            Some(callback) => callback(event),
            None => Ok(()),
        }
    }
}

impl crate::Cloud139 {
    /// 为返回的客户端及其后续克隆启用受管执行。原有其他客户端不受影响。
    ///
    /// 写入前必须通过同步回调，分片之间检查控制信号，完成后立即交付回执。
    /// 下载要求父目录已存在且默认禁止覆盖，条件替换仍须校验版本。
    /// 完成上传的提交不自动重试，批量操作逐项核查。即使回调始终返回成功，
    /// 这些限制也会生效。回执保存失败时写入可能已经完成，请先核查再重试。
    #[must_use]
    pub fn with_managed_execution(
        mut self,
        callback: impl Fn(Event) -> Result<(), ClientError> + Send + Sync + 'static,
    ) -> Self {
        self.http.execution = Execution(Some(Arc::new(callback)));
        self
    }
}
