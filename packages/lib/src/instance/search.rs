use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::EntryRef;
use crate::protocol;
use crate::services::search::{self, SearchOptions, SearchPage};

impl PersonalDrive<'_> {
    /// 在指定目录及其子目录中按名称搜索，返回第一页。传入 `/` 搜索整个个人云。
    pub async fn search<'r>(
        self,
        keyword: &str,
        path: impl Into<EntryRef<'r>> + Send,
    ) -> Result<SearchPage, ClientError> {
        self.search_with_options(keyword, path, SearchOptions::default())
            .await
    }

    /// 在指定目录及其子目录中按名称搜索，仅请求指定页。
    /// 非根目录需提供路径以校验搜索结果范围，可同时指定预期 ID。
    pub async fn search_with_options<'r>(
        self,
        keyword: &str,
        path: impl Into<EntryRef<'r>> + Send,
        options: SearchOptions,
    ) -> Result<SearchPage, ClientError> {
        self.search_at(protocol::ROUTE_POLICY_URL, keyword, path, options)
            .await
    }

    /// 通过指定的受信任路由查询搜索服务。路由和返回的服务地址均会收到账号凭据。
    pub async fn search_at<'r>(
        self,
        route: &str,
        keyword: &str,
        path: impl Into<EntryRef<'r>> + Send,
        options: SearchOptions,
    ) -> Result<SearchPage, ClientError> {
        search::search(
            self.client.config(),
            &self.client.http,
            route,
            keyword,
            path.into(),
            options,
        )
        .await
    }
}
