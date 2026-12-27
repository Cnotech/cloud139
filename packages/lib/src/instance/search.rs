use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::EntryRef;
use crate::services::search::{self, SearchOptions, SearchPage};

impl PersonalDrive<'_> {
    /// 在指定目录及其子目录中按名称搜索，返回第一页。传入 `/` 搜索整个个人云。
    ///
    /// # 条目定位
    /// 推荐路径或带路径条目，提供 ID 时复核身份。纯 ID 默认拒绝，显式允许后可能遍历全盘。 详见 [crate::EntryRef]。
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
    /// 推荐路径或带路径条目，提供 ID 时复核身份。纯 ID 默认拒绝，显式允许后可能遍历全盘。 详见 [crate::EntryRef]。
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
