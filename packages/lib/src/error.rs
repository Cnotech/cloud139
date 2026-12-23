//! 库的错误类型与通用错误构造。

use std::{error, fmt};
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
pub enum ClientError {
    /// 网络传输或 HTTP 状态错误。
    #[error("HTTP 错误: {0}")]
    Http(#[source] Box<dyn error::Error + Send + Sync>),
    /// 云端拒绝操作或返回无效数据。
    #[error("API 错误: {0}")]
    Api(ApiError),
    /// 云侧临时故障（例如系统服务调用超时）：同一请求重试有恢复可能。
    ///
    /// 与 [`ClientError::Api`] 显示相同，只有重试判定认这个标记。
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
    #[error("云端同名条目冲突")]
    ForceRequired,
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
    /// 带操作上下文的客户端错误。
    #[error("{message}: {source}")]
    #[non_exhaustive]
    Context {
        /// 失败操作的上下文。
        message: String,
        /// 原始错误。
        #[source]
        source: Box<ClientError>,
    },
    /// 保留原始错误链的操作失败。
    #[error("{0}")]
    Operation(#[source] Box<dyn error::Error + Send + Sync>),
    /// 分片上传连续 90 秒没有进展：本地判定为停滞，不在原地重试——重试要再等满一个窗口。
    #[error("{0}")]
    TransferStalled(String),
    /// 请求级重试用尽后仍失败；保留实际尝试次数供同步报告统计。
    #[error("重试 {attempts} 次后仍失败: {source}")]
    #[non_exhaustive]
    Retried {
        /// 不含首次请求的实际重试次数。
        attempts: u32,
        /// 原始错误。
        #[source]
        source: Box<ClientError>,
    },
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

/// 目录上传中单个文件的失败。
#[derive(Debug, Error)]
#[error("上传 {path} 失败；此前条目可能已完成: {error}")]
#[non_exhaustive]
pub struct UploadFailure {
    /// 相对于源目录的文件路径。
    pub path: String,
    /// 文件操作失败的原因。
    #[source]
    pub error: ClientError,
}

/// 目录上传中部分文件失败。已上传的文件会保留。
#[derive(Debug)]
#[non_exhaustive]
pub struct UploadIncomplete {
    /// 成功上传的文件数。
    pub uploaded: usize,
    /// 每个失败文件及其原因。
    pub failures: Vec<UploadFailure>,
}

impl fmt::Display for UploadIncomplete {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "目录上传未完成: 成功 {} 个，失败 {} 个",
            self.uploaded,
            self.failures.len()
        )?;
        for failure in &self.failures {
            write!(f, "；{failure}")?;
        }
        Ok(())
    }
}

impl error::Error for UploadIncomplete {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        self.failures.first().map(|failure| failure as _)
    }
}

impl ClientError {
    fn causes(&self) -> impl Iterator<Item = &(dyn error::Error + 'static)> {
        std::iter::successors(Some(self as &(dyn error::Error + 'static)), |err| {
            // 展开上下文中的装箱错误，保留对具体客户端错误类型的判断。
            match err.downcast_ref::<Self>() {
                Some(Self::Context { source, .. }) => Some(source.as_ref()),
                _ => err.source(),
            }
        })
    }

    /// 整个错误链中是否有网络超时、IO 超时或传输停滞。
    pub fn is_timeout(&self) -> bool {
        self.causes().any(|cause| {
            matches!(cause.downcast_ref::<Self>(), Some(Self::TransferStalled(_)))
                || cause
                    .downcast_ref::<reqwest::Error>()
                    .is_some_and(|e| e.is_timeout())
                || cause
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::TimedOut)
        })
    }

    /// 故障是否可能自行恢复。重试前还需判断本次操作是否可安全重放。
    pub fn is_transient(&self) -> bool {
        crate::utils::retry::transient_causes(self.causes())
    }

    /// 是否缺少目标文件、目录或配置。
    pub fn is_not_found(&self) -> bool {
        self.causes().any(|cause| {
            matches!(
                cause.downcast_ref::<Self>(),
                Some(
                    Self::FileNotFound
                        | Self::UploadDirectoryNotFound { .. }
                        | Self::SyncDirectoryNotFound { .. }
                )
            ) || matches!(
                cause.downcast_ref::<ConfigError>(),
                Some(ConfigError::NotFound)
            ) || cause
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        }) || self.http_status() == Some(404)
    }

    /// 返回错误链中的 HTTP 状态码，未收到响应时通常为 None。
    pub fn http_status(&self) -> Option<u16> {
        self.causes().find_map(|e| match e.downcast_ref::<Self>() {
            Some(Self::RangeNotSatisfiable { .. }) => Some(416),
            Some(Self::Api(api) | Self::ApiTransient(api)) => api.status,
            _ => e
                .downcast_ref::<reqwest::Error>()?
                .status()
                .map(|s| s.as_u16()),
        })
    }

    /// 从带上下文或重试信息的错误中提取云端业务码。
    pub fn api_code(&self) -> Option<&str> {
        self.causes().find_map(|e| match e.downcast_ref::<Self>() {
            Some(Self::Api(api) | Self::ApiTransient(api)) => api.code.as_deref(),
            _ => None,
        })
    }

    pub(crate) fn api(message: String) -> Self {
        Self::Api(message.into())
    }

    pub(crate) fn local_io(label: &str, path: &std::path::Path, error: std::io::Error) -> Self {
        Self::Io(error).context(format!("{label} {}", path.display()))
    }

    pub(crate) fn with_remote_path(self, label: &str, path: &str) -> Self {
        match self {
            Self::RemoteNotDirectory { .. } => self,
            _ => self.context(format!("{label} {path}")),
        }
    }

    pub(crate) fn context(self, message: impl Into<String>) -> Self {
        Self::Context {
            message: message.into(),
            source: Box::new(self),
        }
    }

    pub(crate) fn from_anyhow(error: anyhow::Error) -> Self {
        if error.chain().next().is_some_and(|cause| cause.is::<Self>()) {
            match error.downcast() {
                Ok(error) => error,
                Err(error) => Self::Operation(error.into_boxed_dyn_error()),
            }
        } else {
            Self::Operation(error.into_boxed_dyn_error())
        }
    }
}

/// 读取、解析或保存 TOML 配置时的错误。
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum ConfigError {
    /// 文件或网络 IO 操作失败。
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
    /// 配置内容无效，诊断不包含原文。
    #[error("TOML 解析错误: {0}")]
    TomlDe(#[source] ConfigParseError),
    /// 无法将配置写为 TOML。
    #[error("TOML 序列化错误: {0}")]
    TomlSer(#[source] Box<dyn error::Error + Send + Sync>),
    /// 候选配置路径均不存在。
    #[error("配置文件未找到")]
    NotFound,
}

pub(crate) fn invalid(message: impl Into<String>) -> ClientError {
    ClientError::Other(message.into())
}

impl ClientError {
    pub(crate) fn http(error: reqwest::Error) -> Self {
        Self::Http(Box::new(error.without_url()))
    }
    pub(crate) fn background(error: tokio::task::JoinError) -> Self {
        Self::BackgroundTask(Box::new(error))
    }
}

/// 脱敏的 TOML 错误位置。解析器的原始诊断可能包含整份配置，不能加入错误链。
#[derive(Debug)]
#[non_exhaustive]
pub struct ConfigParseError {
    /// 从 1 开始的行号。
    pub line: Option<usize>,
    /// 从 1 开始的字符列号。
    pub column: Option<usize>,
}

impl fmt::Display for ConfigParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let (Some(line), Some(column)) = (self.line, self.column) {
            write!(f, "第 {line} 行第 {column} 列，")?;
        }
        f.write_str("请检查配置语法、必填字段和字段类型")
    }
}
impl error::Error for ConfigParseError {}

impl ConfigError {
    pub(crate) fn parse(text: &str, error: toml::de::Error) -> Self {
        let Some(prefix) = error.span().and_then(|span| text.get(..span.start)) else {
            return Self::TomlDe(ConfigParseError {
                line: None,
                column: None,
            });
        };
        let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
        let column = prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1;
        Self::TomlDe(ConfigParseError {
            line: Some(line),
            column: Some(column),
        })
    }
}
