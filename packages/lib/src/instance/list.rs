use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::{EntryRef, Target};
use crate::services::list::{self, ListOptions, ListPages, ListPagesOptions, ListResult};

impl<'a> PersonalDrive<'a> {
    /// 列出指定目录的第一页，最多返回 100 个条目。
    /// 列表条目缺少有效标识、名称或类型时返回错误。
    ///
    /// 为计算条目总数，会读取服务端的所有分页。传入目录 ID 时跳过路径查找。
    pub async fn list<'r>(
        self,
        path: impl Into<EntryRef<'r>> + Send,
    ) -> Result<ListResult, ClientError> {
        self.list_with_options(path, ListOptions::default()).await
    }

    /// 返回指定目录的一页直属条目，并遍历服务端分页以计算条目总数。
    pub async fn list_with_options<'r>(
        self,
        path: impl Into<EntryRef<'r>> + Send,
        options: ListOptions,
    ) -> Result<ListResult, ClientError> {
        list::list_personal(
            self.client.config(),
            &self.client.http,
            Target::new(path.into())?,
            options,
        )
        .await
    }

    /// 按需翻页，每页请求 100 条，不请求缩略图，也不扫描整个目录计算总数。
    /// 需要调整每页条目数或缩略图规格时，使用 [`Self::list_pages_with_options`]。
    ///
    /// ```no_run
    /// # async fn example(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// let mut pages = cloud.list_pages("/").await?;
    /// while let Some(items) = pages.next_page().await? {
    ///     for item in items {
    ///         println!("{}", item.name);
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn list_pages<'r>(
        self,
        path: impl Into<EntryRef<'r>> + Send,
    ) -> Result<ListPages<'a>, ClientError> {
        self.list_pages_with_options(path, ListPagesOptions::default())
            .await
    }

    /// 按指定选项从第一页开始翻页。每页大小须为正数，实际条数由服务端决定。
    ///
    /// ```no_run
    /// # async fn example(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// use cloud139::{ListPagesOptions, ThumbnailMode};
    ///
    /// let options = ListPagesOptions::default()
    ///     .with_page_size(50)
    ///     .with_thumbnails(ThumbnailMode::Standard);
    /// let mut pages = cloud.list_pages_with_options("/", options).await?;
    /// let first_page = pages.next_page().await?;
    /// # Ok(()) }
    /// ```
    pub async fn list_pages_with_options<'r>(
        self,
        path: impl Into<EntryRef<'r>> + Send,
        options: ListPagesOptions,
    ) -> Result<ListPages<'a>, ClientError> {
        let path = Target::new(path.into())?;
        ListPages::new(
            self.client.config(),
            &self.client.http,
            &path,
            options.page_size,
            options.thumbnails,
        )
        .await
    }

    /// 查询文件或目录元数据。根目录 ID 为 `/`。按非根 ID 查询时从根目录分页查找。
    pub async fn metadata<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
    ) -> Result<crate::Entry, ClientError> {
        list::metadata(
            self.client.config(),
            &self.client.http,
            Target::new(remote.into())?,
        )
        .await
    }

    /// 递归列出指定目录及各子目录的所有条目，按目录分组，包含空目录。
    pub async fn list_recursive<'r>(
        self,
        root: impl Into<EntryRef<'r>> + Send,
    ) -> Result<Vec<ListResult>, ClientError> {
        list::list_recursive(
            self.client.config(),
            &self.client.http,
            Target::new(root.into())?,
        )
        .await
    }
}
