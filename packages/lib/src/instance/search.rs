use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::EntryRef;
use crate::services::search::{self, SearchOptions, SearchPage};

impl PersonalDrive<'_> {
    /// 在指定目录及其子目录中按名称搜索，返回第一页。传入 `/` 搜索整个个人云。
    ///
    /// # 条目定位
    /// 推荐路径或带路径条目，提供 ID 时复核身份。纯 ID 默认拒绝，显式允许后沿父目录逐级查询。 详见 [crate::EntryRef]。
    pub async fn search<'r>(
        self,
        keyword: &str,
        path: impl Into<EntryRef<'r>> + Send,
    ) -> Result<SearchPage, ClientError> {
        self.search_with_options(keyword, path, SearchOptions::default())
            .await
    }

    /// 在指定目录及其子目录中按名称搜索，仅请求指定页。
    ///
    /// # 条目定位
    /// 推荐路径或带路径条目，提供 ID 时复核身份。纯 ID 默认拒绝，显式允许后沿父目录逐级查询。 详见 [crate::EntryRef]。
    ///
    /// 搜索结果携带路径。后续要按 ID 读取时，先解析命中的具体条目。
    /// 以下按每页 50 条读取，按服务端总数判断结束。
    ///
    /// ```no_run
    /// # async fn search(drive: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// use cloud139::{EntryKind, search::SearchOptions};
    /// for page in 1..=i32::MAX {
    ///     let options = SearchOptions::default().with_page(page).with_page_size(50);
    ///     let result = drive.search_with_options("notes", "/docs", options).await?;
    ///     for hit in result.items {
    ///         if hit.kind == EntryKind::File {
    ///             let entry = drive.metadata(&hit.path).await?;
    ///             let stream = drive.open_file(&entry).await?;
    ///         }
    ///     }
    ///     if page as u64 * 50 >= result.total { break; }
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn search_with_options<'r>(
        self,
        keyword: &str,
        path: impl Into<EntryRef<'r>> + Send,
        options: SearchOptions,
    ) -> Result<SearchPage, ClientError> {
        search::search(
            self.client.config(),
            &self.client.http,
            &self.client.route_url(),
            keyword,
            path.into(),
            options,
        )
        .await
    }
}
