use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::{EntryRef, Target};
use crate::services::entry;

impl EntryRef<'_> {
    /// 在删除或取直链前检查路径或 ID 格式，拒绝根目录。仅作本地校验，不确认条目是否存在。
    pub fn validate_non_root(self) -> Result<(), ClientError> {
        Target::non_root(self).map(|_| ())
    }

    /// 将路径解析为同一账号下可复用的 ID。已有 ID 只校验格式，不访问云端或确认存在性。
    pub async fn resolve_id(self, drive: PersonalDrive<'_>) -> Result<String, ClientError> {
        entry::resolve_id(
            drive.client.config(),
            &drive.client.http,
            Target::new(self)?,
        )
        .await
    }
}

impl PersonalDrive<'_> {
    /// 查询文件或目录元数据。根目录 ID 为 `/`。按非根 ID 查询时从根目录分页查找。
    pub async fn metadata<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
    ) -> Result<crate::Entry, ClientError> {
        entry::metadata(
            self.client.config(),
            &self.client.http,
            Target::new(remote.into())?,
        )
        .await
    }

    /// 获取文件或目录的 ID。根目录返回 `/`。普通字符串按路径解析。
    ///
    /// ```no_run
    /// # async fn example(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// use cloud139::EntryRef;
    /// let id = cloud.resolve_id("/a.txt").await?;
    /// let file = cloud.open_file(EntryRef::Id(&id)).await?;
    /// # Ok(()) }
    /// ```
    pub async fn resolve_id<'a>(
        self,
        entry: impl Into<EntryRef<'a>> + Send,
    ) -> Result<String, ClientError> {
        entry.into().resolve_id(self).await
    }
}
