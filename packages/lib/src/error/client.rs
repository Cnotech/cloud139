use super::{config::ConfigError, upload::UploadIncomplete};
use std::error;
use thiserror::Error;

/// 云端业务错误或协议错误。服务端未提供业务码时 code 为 None。
#[derive(Debug, Error)]
#[non_exhaustive]
#[error("{message}")]
pub struct ApiError {
    /// 服务端错误码，保留前导零。
    pub code: Option<String>,
    /// 适合展示的操作及错误说明。
    pub message: String,
    pub(crate) status: Option<u16>,
}

impl ApiError {
    pub(crate) fn new(message: String, code: Option<&str>) -> Self {
        Self {
            message,
            code: code.map(str::to_owned),
            status: None,
        }
    }
    pub(crate) fn status(message: String, status: u16) -> Self {
        Self {
            message,
            code: None,
            status: Some(status),
        }
    }
}

impl From<&str> for ApiError {
    fn from(message: &str) -> Self {
        Self::new(message.to_owned(), None)
    }
}

impl From<String> for ApiError {
    fn from(message: String) -> Self {
        Self::new(message, None)
    }
}

/// 认证、云端请求和文件操作可能返回的错误。
#[non_exhaustive]
#[derive(Error, Debug)]
pub enum ClientErrorDetail {
    /// 分享业务失败。
    #[error("{reason}")]
    #[non_exhaustive]
    Share {
        /// 业务分类。
        reason: crate::share::ShareError,
        /// 底层诊断。
        #[source]
        source: Option<Box<ClientError>>,
    },
    /// 网络传输或 HTTP 状态错误。
    #[error("HTTP 错误: {0}")]
    Http(#[source] Box<dyn error::Error + Send + Sync>),
    /// 云端拒绝操作或返回无效数据。
    #[error("API 错误: {0}")]
    Api(ApiError),
    /// 云侧临时故障（例如系统服务调用超时）：同一请求重试有恢复可能。
    ///
    /// 与 [`ClientErrorDetail::Api`] 显示相同，只有重试判定认这个标记。
    #[error("API 错误: {0}")]
    ApiTransient(ApiError),
    /// 当前没有可用的登录凭据。
    #[error("未登录")]
    NotLoggedIn,
    /// 凭据已过期或缺少续期凭据。
    #[error("Token 已过期")]
    TokenExpired,
    /// 配置文件读写或解析失败。
    #[error("配置错误: {0}")]
    Config(#[from] ConfigError),
    /// 无法解析协议数据。
    #[error("JSON 错误: {0}")]
    Json(#[source] Box<dyn error::Error + Send + Sync>),
    /// 文件或网络 IO 操作失败。
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
    /// 后台任务取消或异常退出。
    #[error("本地后台任务失败: {0}")]
    BackgroundTask(#[source] Box<dyn error::Error + Send + Sync>),
    /// 其他输入或操作错误。
    #[error("其他错误: {0}")]
    Other(String),
    /// 存在同名文件，需显式允许冲突。
    #[error("远程目标文件 {path}: 云端同名条目冲突")]
    #[non_exhaustive]
    FileConflict {
        /// 完整目标路径。
        path: String,
    },
    /// 条目标识格式无效。
    #[error("云端条目标识无效")]
    InvalidEntryId,
    /// 路径、对象身份或版本与预期不符。
    #[error("{0}")]
    EntryChanged(String),
    /// 云端返回的目录总数与同一次查询的分页结果不符。
    #[error("目录条目总数与分页结果不一致")]
    InconsistentDirectoryTotal,
    /// 操作系统报告共享或锁冲突。
    #[error("文件被占用")]
    FileBusy,
    /// 距上次修改尚未达到稳定期。
    #[error("文件尚未稳定，还需 {0} 秒")]
    FileUnstable(u32),
    /// 检测期间本地文件发生了变化。
    #[error("检测到本地文件写入或替换，需重新扫描")]
    FileChanging,
    /// 父目录链成环或超过查询上限。
    #[error("{0}")]
    LookupLimitExceeded(String),
    /// 参数校验失败。
    #[error("{0}")]
    InvalidInput(String),
    /// 写入可能已经发生，需要核实服务端结果。
    #[error("{0}")]
    OutcomeUnknown(String),
    /// 远程目录路径被普通文件占用。
    #[error("远程路径 {path} 是文件，需要指定目录")]
    #[non_exhaustive]
    RemoteNotDirectory {
        /// 指向文件的路径，可能只是请求路径的前缀。
        path: String,
    },
    /// 创建目录时目标目录已存在。
    #[error("远程目录 {path} 已存在")]
    #[non_exhaustive]
    DirectoryExists {
        /// 已存在的目录路径。
        path: String,
    },
    /// 同名冲突涉及目录，允许同名文件也不能继续。
    #[error("远程目标 {path} 已存在同名{kind}", kind = if *.existing_is_dir { "目录" } else { "文件" })]
    #[non_exhaustive]
    DirectoryConflict {
        /// 发生冲突的完整目标路径。
        path: String,
        /// 已有条目是否为目录。
        existing_is_dir: bool,
    },
    /// 递归下载时，本地已有条目与要写入的条目类型不同。
    #[error("本地目标 {target} 已存在同名{kind}", target = crate::display_native_path(.path), kind = if *.existing_is_dir { "目录" } else { "文件" })]
    #[non_exhaustive]
    LocalDirectoryConflict {
        /// 发生冲突的本地路径。
        path: std::path::PathBuf,
        /// 已有条目是否为目录。
        existing_is_dir: bool,
    },
    /// 源路径无效。
    #[error("无效的源文件路径")]
    InvalidSourcePath,
    /// 找不到文件或目录。
    #[error("文件不存在")]
    FileNotFound,
    /// 单文件上传时找不到指定的云端目标目录。
    #[error("云端目标目录不存在：{path}")]
    #[non_exhaustive]
    UploadDirectoryNotFound {
        /// 规范化后的云端目录路径。
        path: String,
        /// 解析目录时的原始错误。
        #[source]
        source: Box<ClientError>,
    },
    /// 不允许对根目录执行此操作。
    #[error("不能操作根目录")]
    CannotOperateOnRoot,
    /// 缺少有效的源条目。
    #[error("没有有效的源文件需要处理")]
    NoSourceFiles,
    /// 当前只支持个人云。
    #[error("未实现：当前仅支持个人云")]
    UnsupportedStorage,
    /// 目录下载需要启用递归。
    #[error("下载目录需要启用递归")]
    UnsupportedDownloadDirectory,
    /// 移除目录需要启用递归。
    #[error("删除目录需要启用递归")]
    RecursiveRemoveRequired,
    /// 页码或每页条目数小于 1。
    #[error("页码和每页数量必须大于 0")]
    InvalidPagination,
    /// 下载区间为空或倒置。
    #[error("无效的下载区间")]
    InvalidRange,
    /// 云端拒绝请求的字节区间。
    #[error("下载区间超出文件范围")]
    #[non_exhaustive]
    RangeNotSatisfiable {
        /// 服务端报告的完整长度。
        total_size: Option<u64>,
    },
    /// 路径或文件标识无效。
    #[error("无效的文件路径")]
    InvalidFilePath,
    /// 操作被取消。
    #[error("操作被取消")]
    OperationCancelled,
    /// 无法构造请求头。
    #[error("无效的请求头: {0}")]
    InvalidHeader(String),
    /// 保留原始错误链的操作失败。
    #[error("{0}")]
    Operation(#[source] Box<dyn error::Error + Send + Sync>),
    /// 分片上传连续 90 秒没有进展：本地判定为停滞，不在原地重试——重试要再等满一个窗口。
    #[error("{0}")]
    TransferStalled(String),
    /// 上传目录时有文件失败。
    #[error(transparent)]
    UploadIncomplete(#[from] UploadIncomplete),
    /// 两个同步端点属于同一侧。
    #[error("同步的源和目标必须分别位于本地和云端")]
    #[non_exhaustive]
    InvalidSyncEndpoints {
        /// 为真时两个端点都是云端路径。
        both_remote: bool,
    },
    /// 找不到同步所需的远程根目录。
    #[error("远程目录 {path} 不存在")]
    #[non_exhaustive]
    SyncDirectoryNotFound {
        /// 规范化后的远程目录路径。
        path: String,
        /// 解析目录时的原始错误。
        #[source]
        source: Box<ClientError>,
    },
    /// 内容校验只适用于上传。
    #[error("内容校验仅支持从本地同步到云端")]
    VerifyRequiresUpload,
    /// 内容校验要求单任务执行。
    #[error("内容校验要求并发数为 1")]
    VerifyRequiresSerial,
    /// 校验和清理要求至少一个源文件。
    #[error("校验并删除多余条目时至少需要一个源文件")]
    VerifyDeleteRequiresSourceFile,
    /// 单文件不能清理目标目录。
    #[error("仅同步单个文件时无法删除目标端的多余条目")]
    DeleteRequiresDirectory,
    /// 同步并发数量超出范围。
    #[error("同步并发数量必须介于 1 和 {max} 之间")]
    #[non_exhaustive]
    InvalidSyncJobs {
        /// 允许的最大并发数。
        max: usize,
    },
}

/// 面向调用方的业务分类。操作上下文和重试次数不改变分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ClientErrorKind {
    /// 分享业务错误。
    Share,
    /// 条目、路径或配置缺失。
    NotFound,
    /// 普通文件同名。
    FileConflict,
    /// 冲突涉及目录。
    DirectoryConflict,
    /// 标识无效。
    InvalidEntryId,
    /// 身份或内容发生变化。
    EntryChanged,
    /// 文件被占用。
    FileBusy,
    /// 尚未达到稳定期。
    FileUnstable,
    /// 检测期间本地文件发生了变化。
    FileChanging,
    /// 父目录链成环或超过查询上限。
    LookupLimitExceeded,
    /// 未登录或凭据失效。
    Authentication,
    /// 配置读取或持久化失败。
    Config,
    /// 操作被取消。
    Cancelled,
    /// 网络、传输或本地操作超时。
    Timeout,
    /// 参数无效。
    InvalidInput,
    /// 请求区间不可满足。
    RangeNotSatisfiable,
    /// 本地文件系统错误。
    Io,
    /// HTTP 通信失败。
    Http,
    /// 云端拒绝请求或返回异常响应。
    Api,
    /// 部分文件上传失败。
    UploadIncomplete,
    /// 写入结果未确认，重试前需核实状态。
    OutcomeUnknown,
    /// 其他执行错误。
    Other,
}

/// 客户端错误。通过 [Self::kind] 判断业务类别，通过 [Self::detail] 读取路径等详情。
/// [Self::is_transient] 只表示故障可能恢复，不能据此重放写操作。
#[derive(Debug)]
#[non_exhaustive]
pub struct ClientError {
    /// 结构化详情，包含原始错误来源。
    pub detail: ClientErrorDetail,
    contexts: Vec<String>,
    retries: u32,
    uncertain: bool,
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for text in self.contexts.iter().rev() {
            write!(f, "{text}: ")?;
        }
        if self.retries > 0 {
            write!(f, "重试 {} 次后仍失败: ", self.retries)?;
        }
        self.detail.fmt(f)
    }
}

impl error::Error for ClientError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        if let ClientErrorDetail::Share { source, .. } = &self.detail {
            return source.as_deref().map(|e| e as &dyn error::Error);
        }
        self.detail.source()
    }
}

impl From<std::io::Error> for ClientError {
    fn from(e: std::io::Error) -> Self {
        Self::new(ClientErrorDetail::Io(e))
    }
}
impl From<ConfigError> for ClientError {
    fn from(e: ConfigError) -> Self {
        Self::new(ClientErrorDetail::Config(e))
    }
}
impl From<UploadIncomplete> for ClientError {
    fn from(e: UploadIncomplete) -> Self {
        Self::new(ClientErrorDetail::UploadIncomplete(e))
    }
}

impl ClientError {
    /// 构造错误，也可由受管执行回调返回。
    pub fn new(detail: ClientErrorDetail) -> Self {
        Self {
            detail,
            contexts: Vec::new(),
            retries: 0,
            uncertain: false,
        }
    }
    /// 取得最具体的客户端错误详情，穿透内部操作包装。
    pub fn detail(&self) -> &ClientErrorDetail {
        self.causes()
            .filter_map(|c| c.downcast_ref::<Self>())
            .find(|e| !matches!(e.detail, ClientErrorDetail::Operation(_)))
            .map_or(&self.detail, |e| &e.detail)
    }
    /// 由外向内的操作上下文。
    pub fn contexts(&self) -> impl Iterator<Item = &str> {
        self.contexts.iter().rev().map(String::as_str)
    }
    /// 实际重试次数，不含首次请求。
    pub fn retries(&self) -> u32 {
        self.causes()
            .filter_map(|e| e.downcast_ref::<Self>().map(|e| e.retries))
            .fold(0, u32::saturating_add)
    }
    pub(crate) fn retried(mut self, attempts: u32) -> Self {
        self.retries = self.retries.saturating_add(attempts);
        self
    }
    pub(crate) fn uncertain(mut self) -> Self {
        self.uncertain = true;
        self
    }
    /// 写入可能已提交，例如在回执持久化失败时。
    pub fn outcome_unknown(&self) -> bool {
        self.causes()
            .filter_map(|e| e.downcast_ref::<Self>())
            .any(|e| e.uncertain || matches!(e.detail, ClientErrorDetail::OutcomeUnknown(_)))
    }
    /// 稳定的业务类别。单个文件失败请查看目录上传或同步的逐项结果。
    pub fn kind(&self) -> ClientErrorKind {
        use ClientErrorDetail::*;
        use ClientErrorKind as K;
        match self.detail() {
            UploadIncomplete(_) => K::UploadIncomplete,
            _ if self.outcome_unknown() => K::OutcomeUnknown,
            NotLoggedIn | TokenExpired => K::Authentication,
            _ if self.http_status() == Some(401) => K::Authentication,
            _ if self.is_timeout() => K::Timeout,
            _ if self.is_not_found() => K::NotFound,
            Io(e) if e.kind() == std::io::ErrorKind::AlreadyExists => K::FileConflict,
            Io(_) => K::Io,
            Http(_) => K::Http,
            Config(_) => K::Config,
            Share { .. } => K::Share,
            Api(_) | ApiTransient(_) | Json(_) => K::Api,
            FileConflict { .. } => K::FileConflict,
            DirectoryConflict { .. }
            | LocalDirectoryConflict { .. }
            | DirectoryExists { .. }
            | RemoteNotDirectory { .. } => K::DirectoryConflict,
            InvalidEntryId => K::InvalidEntryId,
            LookupLimitExceeded(_) => K::LookupLimitExceeded,
            EntryChanged(_) | InconsistentDirectoryTotal => K::EntryChanged,
            FileBusy => K::FileBusy,
            FileUnstable(_) => K::FileUnstable,
            FileChanging => K::FileChanging,
            OperationCancelled => K::Cancelled,
            RangeNotSatisfiable { .. } => K::RangeNotSatisfiable,
            Operation(_) | Other(_) | BackgroundTask(_) => K::Other,
            _ => K::InvalidInput,
        }
    }
    fn causes(&self) -> impl Iterator<Item = &(dyn error::Error + 'static)> {
        std::iter::successors(Some(self as &(dyn error::Error + 'static)), |e| e.source())
    }
    /// 检查超时，包括传输停滞。
    pub fn is_timeout(&self) -> bool {
        self.causes().any(|c| {
            c.downcast_ref::<Self>()
                .is_some_and(|e| matches!(e.detail, ClientErrorDetail::TransferStalled(_)))
                || c.downcast_ref::<reqwest::Error>()
                    .is_some_and(|e| e.is_timeout())
                || c.downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::TimedOut)
        })
    }
    /// 故障是否可能自行恢复。调用方仍需判断能否安全重放。
    pub fn is_transient(&self) -> bool {
        crate::utils::retry::transient_causes(self.causes())
    }
    /// 文件、目录或配置不存在。
    pub fn is_not_found(&self) -> bool {
        self.causes().any(|c| {
            c.downcast_ref::<Self>().is_some_and(|e| {
                matches!(
                    e.detail,
                    ClientErrorDetail::FileNotFound
                        | ClientErrorDetail::UploadDirectoryNotFound { .. }
                        | ClientErrorDetail::SyncDirectoryNotFound { .. }
                )
            }) || matches!(c.downcast_ref::<ConfigError>(), Some(ConfigError::NotFound))
                || c.downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        }) || self.http_status() == Some(404)
    }
    /// HTTP 状态码。
    pub fn http_status(&self) -> Option<u16> {
        self.causes()
            .find_map(|e| match e.downcast_ref::<Self>().map(|c| &c.detail) {
                Some(ClientErrorDetail::RangeNotSatisfiable { .. }) => Some(416),
                Some(ClientErrorDetail::Api(api) | ClientErrorDetail::ApiTransient(api)) => {
                    api.status
                }
                _ => e
                    .downcast_ref::<reqwest::Error>()?
                    .status()
                    .map(|s| s.as_u16()),
            })
    }
    /// 云端业务码，保留前导零。
    pub fn api_code(&self) -> Option<&str> {
        self.causes()
            .find_map(|e| match &e.downcast_ref::<Self>()?.detail {
                ClientErrorDetail::Api(api) | ClientErrorDetail::ApiTransient(api) => {
                    api.code.as_deref()
                }
                _ => None,
            })
    }
    pub(crate) fn entry_changed(message: impl Into<String>) -> Self {
        Self::new(ClientErrorDetail::EntryChanged(message.into()))
    }
    pub(crate) fn api(message: String) -> Self {
        Self::new(ClientErrorDetail::Api(message.into()))
    }
    pub(crate) fn local_io(label: &str, path: &std::path::Path, error: std::io::Error) -> Self {
        Self::from(error).context(format!("{label} {}", crate::display_native_path(path)))
    }
    pub(crate) fn with_remote_path(self, label: &str, path: &str) -> Self {
        match self.detail {
            ClientErrorDetail::RemoteNotDirectory { .. } => self,
            _ => self.context(format!("{label} {path}")),
        }
    }
    pub(crate) fn context(mut self, message: impl Into<String>) -> Self {
        self.contexts.push(message.into());
        self
    }
    pub(crate) fn from_anyhow(error: anyhow::Error) -> Self {
        if error.chain().next().is_some_and(|e| e.is::<Self>()) {
            return error.downcast().unwrap_or_else(|e| {
                Self::new(ClientErrorDetail::Operation(e.into_boxed_dyn_error()))
            });
        }
        Self::new(ClientErrorDetail::Operation(error.into_boxed_dyn_error()))
    }
    pub(crate) fn http(error: reqwest::Error) -> Self {
        Self::new(ClientErrorDetail::Http(Box::new(error.without_url())))
    }
    pub(crate) fn background(error: tokio::task::JoinError) -> Self {
        Self::new(ClientErrorDetail::BackgroundTask(Box::new(error)))
    }
}
pub(crate) fn invalid(message: impl Into<String>) -> ClientError {
    ClientError::new(ClientErrorDetail::InvalidInput(message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_and_retries_preserve_conflict() {
        let error = ClientError::new(ClientErrorDetail::FileConflict { path: "/a".into() });
        assert_eq!(error.kind(), ClientErrorKind::FileConflict);
        let error = error.context("上传").retried(2);
        assert_eq!(error.kind(), ClientErrorKind::FileConflict);
        assert_eq!(error.retries(), 2);
        assert!(matches!(error.detail(), ClientErrorDetail::FileConflict {path} if path == "/a"));
    }
}
