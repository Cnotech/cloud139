use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::{EntryRef, Target};
use crate::services::delete::{self, PendingRemoval, RemoveOptions};

impl<'a> PersonalDrive<'a> {
    /// 将云端文件移入回收站，等待云端确认完成。
    ///
    /// # 条目定位
    /// 推荐路径或带路径条目，提供 ID 时复核身份。纯 ID 默认拒绝，显式允许后沿父目录逐级查询。 详见 [crate::EntryRef]。
    pub async fn remove<'r>(self, path: impl Into<EntryRef<'r>> + Send) -> Result<(), ClientError> {
        self.remove_with_options(path, RemoveOptions::default())
            .await
    }

    /// 将文件或目录移入回收站，等待云端确认完成。移除目录要求显式启用递归。
    ///
    /// # 条目定位
    /// 推荐路径或带路径条目，提供 ID 时复核身份。纯 ID 默认拒绝，显式允许后沿父目录逐级查询。 详见 [crate::EntryRef]。
    pub async fn remove_with_options<'r>(
        self,
        path: impl Into<EntryRef<'r>> + Send,
        options: RemoveOptions,
    ) -> Result<(), ClientError> {
        self.prepare_remove(path, options).await?.execute().await
    }

    /// 查找回收目标并检查目录递归选项，供调用方在执行前确认。
    /// 只有调用 [`PendingRemoval::execute`] 才会移入回收站。
    ///
    /// # 条目定位
    /// 推荐路径或带路径条目，提供 ID 时复核身份。纯 ID 默认拒绝，显式允许后沿父目录逐级查询。 详见 [crate::EntryRef]。
    pub async fn prepare_remove<'r>(
        self,
        path: impl Into<EntryRef<'r>> + Send,
        options: RemoveOptions,
    ) -> Result<PendingRemoval<'a>, ClientError> {
        delete::prepare(
            self.client.config(),
            &self.client.http,
            Target::non_root(path.into())?.with_policy(self.client.http.id_lookup_policy)?,
            options.recursive,
        )
        .await
    }
}
