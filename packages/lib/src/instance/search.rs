use super::PersonalDrive;
use crate::error::ClientError;
use crate::protocol;
use crate::services::search::{self, SearchOptions, SearchPage};

impl PersonalDrive<'_> {
    /// 在指定目录及其子目录中按名称搜索，返回第一页。传入 `/` 搜索整个个人云。
    pub async fn search(self, keyword: &str, path: &str) -> Result<SearchPage, ClientError> {
        self.search_with_options(keyword, path, SearchOptions::default())
            .await
    }

    /// 在指定目录及其子目录中按名称搜索，仅请求指定页。
    pub async fn search_with_options(
        self,
        keyword: &str,
        path: &str,
        options: SearchOptions,
    ) -> Result<SearchPage, ClientError> {
        search::search(
            self.client.config(),
            &self.client.http,
            protocol::ROUTE_POLICY_URL,
            keyword,
            path,
            options,
        )
        .await
    }
}
