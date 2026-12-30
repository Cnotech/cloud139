use super::PersonalDrive;
use crate::{
    ClientError, EntryRef,
    client::api::{
        personal::client::{ListingRetry, PersonalClient},
        share::Api,
    },
    services::share,
    share::*,
};
impl<'a> PersonalDrive<'a> {
    fn shares(self) -> Api<'a> {
        let origin = crate::protocol::WEB_ORIGIN;
        #[cfg(feature = "test-support")]
        let origin = self.client.endpoint.as_ref().map_or(origin, |t| t.origin());
        Api::new(
            &self.client.http,
            self.client.config(),
            origin,
            self.client.route_url(),
        )
    }
    /// 查询本人发出的分享，摘要不包含提取码。
    pub async fn list_shares(self, page: SharePage) -> Result<ShareList, ClientError> {
        share::list(&self.shares(), page).await
    }
    /// 按 ID 在本人发出列表查找分享详情。
    pub async fn share_detail(self, id: &ShareId) -> Result<ShareDetail, ClientError> {
        share::detail(&self.shares(), id).await
    }
    /// 只读访问分享的一层目录。缺码时返回 ShareError::CodeRequired。
    pub async fn open_share(
        self,
        link: &ShareLink,
        path: &str,
        page: SharePage,
    ) -> Result<SharedDirectory, ClientError> {
        share::open::open(&self.shares(), link, path, page).await
    }
    /// 核对全部记录后一次撤销，提交后逐项返回状态。
    pub async fn cancel_shares(self, ids: &[ShareId]) -> Result<CancelReport, ClientError> {
        share::cancel(&self.shares(), ids).await
    }
    async fn selection(
        self,
        entries: &[EntryRef<'_>],
    ) -> Result<share::create::Selection, ClientError> {
        if entries.is_empty() {
            return Err(ShareError::SelectionInvalid.error());
        }
        for entry in entries {
            entry.validate_non_root()?;
        }
        let listing =
            PersonalClient::connect(self.client.config(), &self.client.http, ListingRetry::None)
                .await?;
        share::create::select(&listing, entries).await
    }
    /// 仅预检创建范围，不发起写入，提交时仍会重新校验。
    pub async fn check_share_sources(self, entries: &[EntryRef<'_>]) -> Result<(), ClientError> {
        self.selection(entries).await.map(drop)
    }
    /// 一次创建同级条目的分享，交付链接前核对实际条目。
    pub async fn create_share(
        self,
        entries: &[EntryRef<'_>],
        options: ShareOptions,
    ) -> Result<CreatedShare, ClientError> {
        let selected = self.selection(entries).await?;
        let domain = self.client.account_domain().await?;
        share::create::create(&self.shares(), domain, selected, options).await
    }
}
