use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::{EntryRef, Target};
use crate::services::entry;

impl EntryRef<'_> {
    /// 在删除或取直链前检查路径或 ID 格式，拒绝根目录。仅作本地校验，不确认条目是否存在。
    pub fn validate_non_root(self) -> Result<(), ClientError> {
        Target::non_root(self).map(|_| ())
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

    /// 获取文件或目录的 ID。根目录返回 `/`。普通字符串按路径解析。已有 ID 只校验格式，不访问云端。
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
        entry::resolve_id(
            self.client.config(),
            &self.client.http,
            Target::new(entry.into())?,
        )
        .await
    }
}

impl PersonalDrive<'_> {
    /// 按原条目标识查找当前绝对路径，只读操作。
    pub async fn locate_entry(self, id: &str) -> Result<String, ClientError> {
        use crate::client::api::personal::client::{ListingRetry, PersonalClient};
        let listing =
            PersonalClient::connect(self.client.config(), &self.client.http, ListingRetry::None)
                .await?;
        Ok(
            entry::resolve_entry(&listing, Target::new(EntryRef::Id(id))?)
                .await?
                .path,
        )
    }
}
