use super::PersonalDrive;
use crate::error::ClientError;
use crate::services::trash::{self, TrashListOptions, TrashPage};

impl PersonalDrive<'_> {
    /// 列出回收站第一页，默认请求 100 条。后续页使用 [`Self::list_trash_with_options`]。
    pub async fn list_trash(self) -> Result<TrashPage, ClientError> {
        self.list_trash_with_options(TrashListOptions::default())
            .await
    }

    /// 只请求一页回收站条目，不统计总数。
    ///
    /// ```no_run
    /// # async fn example(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// use cloud139::trash::TrashListOptions;
    /// let mut options = TrashListOptions::default().with_page_size(50);
    /// loop {
    ///     let page = cloud.list_trash_with_options(options.clone()).await?;
    ///     for item in page.items {
    ///         println!("{}", item.name);
    ///     }
    ///     let Some(cursor) = page.next_cursor else { break };
    ///     options = options.with_cursor(cursor);
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn list_trash_with_options(
        self,
        options: TrashListOptions,
    ) -> Result<TrashPage, ClientError> {
        trash::list(self.client.config(), &self.client.http, options).await
    }

    /// 提交 1 至 100 个不同的 [`crate::trash::TrashEntry::id`]，还原位置由云端决定。
    /// 等待云端确认全部条目成功，列表可能稍后才更新。部分成功或等待超时会返回错误。
    pub async fn restore_from_trash(self, ids: &[String]) -> Result<(), ClientError> {
        trash::restore(self.client.config(), &self.client.http, ids).await
    }

    /// 永久删除 1 至 100 个不同的 [`crate::trash::TrashEntry::id`]。目录及其内容一并删除，无法恢复。
    ///
    /// 提交前会分页核对整批标识，任一条目未找到时返回 [`crate::ClientErrorKind::NotFound`]，整批不提交。
    /// 核对和提交并非原子操作，
    /// 请勿同时还原这些条目。等待云端确认全部条目成功，列表可能稍后才更新。部分成功或等待超时会返回错误。
    pub async fn purge_from_trash(self, ids: &[String]) -> Result<(), ClientError> {
        trash::purge(self.client.config(), &self.client.http, ids).await
    }
}
