use super::PersonalDrive;
use crate::error::ClientError;
use crate::services::list::{self, ListOptions, ListPages, ListPagesOptions, ListResult};
use crate::utils::remote_path;

impl<'a> PersonalDrive<'a> {
    /// 列出指定目录的第一页，最多返回 100 个条目。
    ///
    /// 为计算条目总数，会读取服务端的所有分页。
    pub async fn list(self, path: &str) -> Result<ListResult, ClientError> {
        self.list_with_options(path, ListOptions::default()).await
    }

    /// 返回指定目录的一页直属条目，并遍历服务端分页以计算条目总数。
    pub async fn list_with_options(
        self,
        path: &str,
        options: ListOptions,
    ) -> Result<ListResult, ClientError> {
        list::list_personal(self.client.config(), &self.client.http, path, options).await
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
    pub async fn list_pages(self, path: &str) -> Result<ListPages<'a>, ClientError> {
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
    pub async fn list_pages_with_options(
        self,
        path: &str,
        options: ListPagesOptions,
    ) -> Result<ListPages<'a>, ClientError> {
        let path = remote_path::normalize(path)?;
        ListPages::new(
            self.client.config(),
            &self.client.http,
            &path,
            options.page_size,
            options.thumbnails,
        )
        .await
    }

    /// 查询文件或目录元数据。根目录返回不含文件标识的目录条目。
    pub async fn metadata(self, remote: &str) -> Result<crate::FileItem, ClientError> {
        list::metadata(self.client.config(), &self.client.http, remote).await
    }

    /// 递归列出指定目录及各子目录的所有条目，按目录分组，包含空目录。
    pub async fn list_recursive(self, root: &str) -> Result<Vec<ListResult>, ClientError> {
        list::list_recursive(self.client.config(), &self.client.http, root).await
    }
}
