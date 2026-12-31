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
    /// 已核对来源及目标，准备提交单项分享转存。
    SaveShare,
    /// 创建本地目录，逐层授权。
    #[non_exhaustive]
    CreateLocalDir {
        /// 将创建的目录。
        path: std::path::PathBuf,
    },
    /// 删除已核实的本地文件或空目录。
    #[non_exhaustive]
    RemoveLocal {
        /// 将删除的条目。
        path: std::path::PathBuf,
        /// 是否为空目录。
        directory: bool,
    },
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
pub(crate) struct Execution(Option<Arc<Managed>>);

struct Managed {
    callback: Box<Callback>,
    stopped: std::sync::Mutex<bool>,
}

impl Execution {
    pub(crate) fn managed(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn stopped(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|state| *state.stopped.lock().unwrap())
    }

    pub(crate) fn emit(&self, event: Event) -> Result<(), ClientError> {
        let Some(state) = &self.0 else { return Ok(()) };
        let mut stopped = state.stopped.lock().unwrap();
        // 已放行的在途请求仍要交付回执，拒绝一切后续授权。
        if *stopped && !matches!(event, Event::Receipt(_)) {
            return Err(ClientError::new(
                crate::ClientErrorDetail::OperationCancelled,
            ));
        }
        let receipt = matches!(event, Event::Receipt(_));
        let result = (state.callback)(event).map_err(|e| if receipt { e.uncertain() } else { e });
        *stopped |= result.is_err();
        result
    }

    pub(crate) async fn create_dirs(&self, path: &std::path::Path) -> Result<(), ClientError> {
        if !self.managed() {
            return tokio::fs::create_dir_all(path)
                .await
                .map_err(|e| ClientError::local_io("本地目标目录", path, e));
        }
        let mut missing = Vec::new();
        for dir in path.ancestors().take_while(|p| !p.as_os_str().is_empty()) {
            match tokio::fs::symlink_metadata(dir).await {
                Ok(meta) if meta.is_dir() => break,
                Ok(_) => return Err(crate::error::invalid("本地目标不是目录")),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing.push(dir),
                Err(e) => return Err(ClientError::local_io("本地目标目录", dir, e)),
            }
        }
        for dir in missing.into_iter().rev() {
            self.emit(Event::Intent(Step::CreateLocalDir {
                path: dir.to_owned(),
            }))?;
            crate::utils::path::check_local_path(dir).await?;
            tokio::fs::create_dir(dir)
                .await
                .map_err(|e| ClientError::local_io("本地目标目录", dir, e))?;
            self.emit(Event::Receipt(Receipt::Done))?;
        }
        Ok(())
    }
}

impl crate::Cloud139 {
    /// 为返回的客户端及其后续克隆启用受管执行。原有其他客户端不受影响。
    ///
    /// 写入前必须通过同步回调，分片之间检查控制信号，完成后立即交付回执。
    /// 请为每个并行任务独立绑定回调以关联意图和回执。受管同步按顺序执行。
    /// 同一绑定的回调串行调用，不可在回调中重入。返回错误后该绑定及其克隆停止授权，
    /// 已放行的请求可能完成并继续交付回执。恢复前须核实结果并重新绑定。
    /// 本地建目录逐层授权，删除逐项授权，下载时间戳随临时文件发布。
    /// 单文件下载要求父目录已存在且默认禁止覆盖，条件替换仍须校验版本。
    /// 完成上传的提交不自动重试，批量操作逐项核查。即使回调始终返回成功，
    /// 这些限制也会生效。回执保存失败时写入可能已经完成，请先核查再重试。
    ///
    /// 示例为单个复制任务新建专用日志。日志含对象标识，使用访问受限的目录。
    /// 先保存意图，再保存任务号。进程中断后，按 [crate::PersonalDrive::wait_batch] 只读恢复。
    /// 若只有意图没有任务号，应核查目标目录，不能假定请求没有发出。
    ///
    /// ```no_run
    /// # async fn copy(client: cloud139::Cloud139, journal: &std::path::Path) -> Result<(), cloud139::ClientError> {
    /// use cloud139::execution::{Event, Step, Receipt};
    /// use std::io::Write;
    /// let file = std::fs::File::create_new(journal)?;
    /// let managed = client.with_managed_execution(move |event| {
    ///     let record = match event {
    ///         Event::Intent(Step::Batch { sources, target, .. }) =>
    ///             serde_json::json!({"copy": sources, "target": target}),
    ///         Event::Receipt(Receipt::Batch(id)) => serde_json::json!({"task": id}),
    ///         Event::Receipt(Receipt::BatchResults(_)) | Event::Check => return Ok(()),
    ///         _ => return Err(cloud139::ClientError::new(cloud139::ClientErrorDetail::OperationCancelled)),
    ///     };
    ///     writeln!(&file, "{record}")?;
    ///     file.sync_all()?;
    ///     Ok(())
    /// });
    /// managed.personal().cp(&["/a.txt".into()], "/backup").await?;
    /// # Ok(()) }
    /// ```
    #[must_use]
    pub fn with_managed_execution(
        mut self,
        callback: impl Fn(Event) -> Result<(), ClientError> + Send + Sync + 'static,
    ) -> Self {
        self.http.execution = Execution(Some(Arc::new(Managed {
            callback: Box::new(callback),
            stopped: Default::default(),
        })));
        self
    }
}
