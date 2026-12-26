use crate::ClientError;
use std::sync::Arc;

/// 批量操作的类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BatchOperation {
    /// 复制。
    Copy,
    /// 移动。
    Move,
    /// 移入回收站。
    Remove,
    /// 还原回收站条目。
    Restore,
    /// 永久删除回收站条目。
    Purge,
}

impl BatchOperation {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Copy => "复制",
            Self::Move => "移动",
            Self::Remove => "移入回收站",
            Self::Restore => "还原回收站条目",
            Self::Purge => "永久删除回收站条目",
        }
    }
}

/// 云端已接收的批量任务及提交时的源条目标识。仅用于只读轮询。
pub struct BatchTask<'a> {
    pub(crate) id: &'a str,
    pub(crate) sources: &'a [String],
    pub(crate) operation: BatchOperation,
}

impl<'a> BatchTask<'a> {
    /// 根据已保存的任务 ID 和原批次构造，拒绝空任务、无效或重复的来源。
    pub fn new(
        id: &'a str,
        sources: &'a [String],
        operation: BatchOperation,
    ) -> Result<Self, ClientError> {
        let mut seen = std::collections::HashSet::new();
        if id.trim().is_empty()
            || id.chars().any(char::is_control)
            || sources.is_empty()
            || sources
                .iter()
                .any(|source| !crate::protocol::is_non_root_file_id(source) || !seen.insert(source))
        {
            return Err(crate::error::invalid("批量任务或来源标识无效"));
        }
        Ok(Self {
            id,
            sources,
            operation,
        })
    }
}

/// 与源条目显式关联的批量结果。
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BatchItemResult {
    /// 原始来源标识。
    pub entry_id: String,
    /// 该来源的执行结果。
    pub status: BatchItem,
}

/// 不包含凭据或签名地址的逐步执行记录。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Step {
    /// 创建目录。
    #[non_exhaustive]
    Mkdir {
        /// 父目录标识。
        parent: String,
        /// 本次请求使用的名称。
        name: String,
    },
    /// 改名。
    #[non_exhaustive]
    Rename {
        /// 云端条目标识。
        id: String,
        /// 本次请求使用的名称。
        name: String,
    },
    /// 批量操作。
    #[non_exhaustive]
    Batch {
        /// 请求类型。
        operation: BatchOperation,
        /// 提交顺序的来源标识。
        sources: Vec<String>,
        /// 复制或移动的目标目录标识。
        target: Option<String>,
    },
    /// 创建上传。
    #[non_exhaustive]
    Upload {
        /// 父目录标识。
        parent: String,
        /// 本次请求使用的名称。
        name: String,
        /// 文件字节数。
        size: u64,
        /// 文件内容的十六进制 SHA-256。
        sha256: String,
    },
    /// 完成上传。
    #[non_exhaustive]
    CompleteUpload {
        /// 父目录标识。
        parent: String,
        /// 云端条目标识。
        id: String,
        /// 文件字节数。
        size: u64,
        /// 文件内容的十六进制 SHA-256。
        sha256: String,
    },
    /// 发布已完成的下载临时文件。
    #[non_exhaustive]
    Publish {
        /// 最终目标路径。
        path: std::path::PathBuf,
        /// 写入完成的临时文件路径。
        temporary: std::path::PathBuf,
        /// 文件内容的十六进制 SHA-256。
        sha256: String,
    },
}

/// 已返回的写入凭据。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Receipt {
    /// 写入明确完成。
    Done,
    /// 返回新建对象 ID。
    Object(String),
    /// 创建上传返回的对象 ID，以及是否已经完成。
    #[non_exhaustive]
    Upload {
        /// 云端条目标识。
        id: String,
        /// 是否已完成上传，无需继续传输分片。
        completed: bool,
    },
    /// 批量任务标识，必须先保存才能轮询。
    Batch(String),
    /// 按请求顺序列出的逐项结果。
    BatchResults(Vec<BatchItem>),
}

/// 单个批量源条目的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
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
#[non_exhaustive]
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
