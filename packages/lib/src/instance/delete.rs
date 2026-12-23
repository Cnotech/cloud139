use super::PersonalDrive;
use crate::error::ClientError;
use crate::services::delete;
use crate::utils::remote_path;

/// 将云端条目移入回收站时的选项。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct RemoveOptions {
    /// 允许将目录及其内容一并移入回收站。
    pub recursive: bool,
}

impl RemoveOptions {
    /// 允许递归移除目录。
    pub fn recursive() -> Self {
        Self { recursive: true }
    }
}

impl<'a> PersonalDrive<'a> {
    /// 不发送请求，检查移除路径是否合法且不指向云端根目录。
    pub fn validate_remove_path(path: &str) -> Result<(), ClientError> {
        remote_path::non_root(path).map(|_| ())
    }

    /// 将云端文件移入回收站，等待云端确认完成。
    pub async fn remove(self, path: &str) -> Result<(), ClientError> {
        self.remove_with_options(path, RemoveOptions::default())
            .await
    }

    /// 将文件或目录移入回收站，等待云端确认完成。移除目录要求显式启用递归。
    pub async fn remove_with_options(
        self,
        path: &str,
        options: RemoveOptions,
    ) -> Result<(), ClientError> {
        self.prepare_remove(path, options).await?.execute().await
    }

    /// 查找回收目标并检查目录递归选项，供调用方在执行前确认。
    /// 只有调用 [`PendingRemoval::execute`](crate::PendingRemoval::execute) 才会移入回收站。
    pub async fn prepare_remove(
        self,
        path: &str,
        options: RemoveOptions,
    ) -> Result<crate::PendingRemoval<'a>, ClientError> {
        delete::prepare(
            self.client.config(),
            &self.client.http,
            path,
            options.recursive,
        )
        .await
    }
}
