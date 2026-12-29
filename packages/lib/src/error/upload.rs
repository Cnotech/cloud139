use super::client::ClientError;
use std::{error, fmt};
use thiserror::Error;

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
        write!(f, "目录上传未完成: ")?;
        if self.uploaded > 0 {
            write!(f, "成功 {} 个，", self.uploaded)?;
        }
        write!(f, "失败 {} 个", self.failures.len())?;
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
