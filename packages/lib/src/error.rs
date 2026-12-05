//! 库的错误类型与通用错误构造。

use std::{error, fmt};
use thiserror::Error;

/// 认证、云端请求和文件操作可能返回的错误。
#[non_exhaustive]
#[derive(Error, Debug)]
pub enum ClientError {
    #[error("HTTP 错误: {0}")]
    Http(#[from] reqwest::Error),
    #[error("API 错误: {0}")]
    Api(String),
    /// 云侧临时故障（例如系统服务调用超时）：同一请求重试有恢复可能。
    ///
    /// 与 [`ClientError::Api`] 显示相同，只有重试判定认这个标记。
    #[error("API 错误: {0}")]
    ApiTransient(String),
    #[error("未登录")]
    NotLoggedIn,
    #[error("Token 已过期")]
    TokenExpired,
    #[error("配置错误: {0}")]
    Config(#[from] ConfigError),
    #[error("JSON 错误: {0}")]
    Json(#[from] serde_json::Error),
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
    #[error("本地后台任务失败: {0}")]
    BackgroundTask(#[from] tokio::task::JoinError),
    #[error("其他错误: {0}")]
    Other(String),
    #[error("云端同名条目冲突")]
    ForceRequired,
    #[error("无效的源文件路径")]
    InvalidSourcePath,
    #[error("文件不存在")]
    FileNotFound,
    #[error("不能操作根目录")]
    CannotOperateOnRoot,
    #[error("没有有效的源文件需要处理")]
    NoSourceFiles,
    #[error("未实现：当前仅支持个人云")]
    UnsupportedStorage,
    #[error("下载目录需要启用递归")]
    UnsupportedDownloadDirectory,
    #[error("删除目录需要启用递归")]
    RecursiveRemoveRequired,
    #[error("页码和每页数量必须大于 0")]
    InvalidPagination,
    #[error("无效的文件路径")]
    InvalidFilePath,
    #[error("操作被取消")]
    OperationCancelled,
    #[error("无效的请求头: {0}")]
    InvalidHeader(String),
    #[error("{message}: {source}")]
    Context {
        message: String,
        #[source]
        source: Box<ClientError>,
    },
    #[error("{0}")]
    Operation(#[source] Box<dyn error::Error + Send + Sync>),
    /// 分片上传连续 90 秒没有进展：本地判定为停滞，不在原地重试——重试要再等满一个窗口。
    #[error("{0}")]
    TransferStalled(String),
    /// 请求级重试用尽后仍失败；保留实际尝试次数供同步报告统计。
    #[error("重试 {attempts} 次后仍失败: {source}")]
    Retried {
        attempts: u32,
        #[source]
        source: Box<ClientError>,
    },
    #[error(transparent)]
    UploadIncomplete(#[from] UploadIncomplete),
    #[error("同步的源和目标必须分别位于本地和云端")]
    InvalidSyncEndpoints { both_remote: bool },
    #[error("内容校验仅支持从本地同步到云端")]
    VerifyRequiresUpload,
    #[error("内容校验要求并发数为 1")]
    VerifyRequiresSerial,
    #[error("校验并删除多余条目时至少需要一个源文件")]
    VerifyDeleteRequiresSourceFile,
    #[error("仅同步单个文件时无法删除目标端的多余条目")]
    DeleteRequiresDirectory,
    #[error("同步并发数量必须介于 1 和 {max} 之间")]
    InvalidSyncJobs { max: usize },
}

/// 目录上传中单个文件的失败。
#[derive(Debug, Error)]
#[error("上传 {path} 失败；此前条目可能已完成: {error}")]
pub struct UploadFailure {
    /// 相对于源目录的文件路径。
    pub path: String,
    /// 文件操作失败的原因。
    #[source]
    pub error: ClientError,
}

/// 目录上传中部分文件失败。已上传的文件会保留。
#[derive(Debug)]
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
pub enum ConfigError {
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),
    #[error("TOML 解析错误: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("TOML 序列化错误: {0}")]
    TomlSer(#[from] toml::ser::Error),
    #[error("配置文件未找到")]
    NotFound,
}

pub(crate) fn invalid(message: impl Into<String>) -> ClientError {
    ClientError::Other(message.into())
}
