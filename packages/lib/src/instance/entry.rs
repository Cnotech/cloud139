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
    /// 查询文件或目录元数据。根目录 ID 为 `/`。优先提供已知路径和 ID。
    ///
    /// # 条目定位
    /// 推荐路径或带路径条目，提供 ID 时复核身份。纯 ID 默认拒绝，显式允许后沿父目录逐级查询。 详见 [crate::EntryRef]。
    pub async fn metadata<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
    ) -> Result<crate::Entry, ClientError> {
        entry::metadata(
            self.client.config(),
            &self.client.http,
            Target::new(remote.into())?.with_policy(self.client.http.id_lookup_policy)?,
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
    ///
    /// # 条目定位
    /// 优先传 ID 或条目，已有 ID 时不查路径，也不复核路径是否匹配。 详见 [crate::EntryRef]。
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
    ///
    /// # 请求成本
    ///
    /// 根 ID `/` 在本地返回。其他 ID 先查询自身，再沿父目录 ID 逐层向上查询，
    /// 每层一次详情请求。例如还原 `/packages/lib/Cargo.toml` 需要三次详情请求。
    /// 不枚举目录。超过 256 层或父目录成环时返回 [crate::ClientErrorKind::LookupLimitExceeded]。
    /// 多次查询不构成原子快照。需要按路径写入时用 [EntryRef::Located] 复核身份。
    pub async fn locate_entry(self, id: &str) -> Result<String, ClientError> {
        use crate::client::api::personal::client::{ListingRetry, PersonalClient};
        let Target::Id(id) = Target::new(EntryRef::Id(id))? else {
            return Ok("/".into());
        };
        let listing =
            PersonalClient::connect(self.client.config(), &self.client.http, ListingRetry::None)
                .await?;
        listing.locate(&id).await.map(|(path, _)| path)
    }
}
