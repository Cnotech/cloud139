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
    /// 在一次路径解析内读完分享目录的直属项。超出上限时拒绝返回部分清单。
    pub async fn scan_shared_directory(
        self,
        link: &ShareLink,
        path: &str,
        limit: usize,
    ) -> Result<Vec<SharedEntry>, ClientError> {
        if limit == 0 || limit >= i32::MAX as usize {
            return Err(crate::error::invalid("分享目录扫描上限无效"));
        }
        // 多取一项，区别恰好达到上限和目录被截断。
        let range = SharePage {
            begin: 1,
            end: limit + 1,
        };
        let directory = share::open::open(&self.shares(), link, path, range).await?;
        if directory.items.len() > limit {
            return Err(crate::error::invalid(format!("分享目录超过 {limit} 项")));
        }
        Ok(directory.items)
    }

    /// 核对全部记录后一次撤销，提交后逐项返回状态。
    pub async fn cancel_shares(self, ids: &[ShareId]) -> Result<CancelReport, ClientError> {
        share::cancel(&self.shares(), ids).await
    }
    async fn selection(
        self,
        entries: &[EntryRef<'_>],
    ) -> Result<share::create::Selection, ClientError> {
        validate_sources(entries)?;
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

impl PersonalDrive<'_> {
    /// 将刚从分享目录读取的单个文件下载至精确路径。每次调用重新获取下载地址。
    pub async fn download_shared_file(
        self,
        entry: &SharedEntry,
        destination: &std::path::Path,
        conflict: crate::download::DownloadConflict<'_>,
    ) -> Result<(), ClientError> {
        use crate::download::DownloadConflict;
        if entry.kind != crate::EntryKind::File
            || (self.client.http.execution.managed()
                && matches!(conflict, DownloadConflict::Overwrite))
        {
            return Err(ShareError::SelectionInvalid.error());
        }
        let api = self.shares();
        let progress = self
            .client
            .progress_factory()
            .and_then(|make| make(&entry.name, entry.size.unwrap_or(0)));
        let mut refreshed = false;
        let result = loop {
            let resource = match api.download(entry).await {
                Ok(link) => link,
                Err(error) => break Err(error),
            };
            let attempt = crate::services::download::transfer::write_download(
                resource,
                destination,
                progress.clone(),
                entry.size.and_then(|n| n.try_into().ok()),
                conflict,
                entry.modified_at.map(|t| t.timestamp()),
            )
            .await;
            // 仅对临时下载地址的拒绝或过期重新取址一次，不重试业务请求或本地发布失败。
            if !refreshed
                && matches!(&attempt, Err(e) if matches!(e.http_status(),Some(401 | 403 | 410)))
            {
                refreshed = true;
                continue;
            }
            break attempt;
        };
        crate::progress::complete_progress(progress.as_ref(), result.is_ok());
        result
    }
    /// 提交一次独立转存，不订阅分享。目标须为已核实的个人云目录，返回任务号，失败时不要自动重放。
    pub async fn save_shared_entry(
        self,
        link: &ShareLink,
        entry: &SharedEntry,
        target: &crate::Entry,
    ) -> Result<String, ClientError> {
        if !target.is_folder() || target.id.is_empty() || entry.link != link.id {
            return Err(ShareError::SelectionInvalid.error());
        }
        self.shares()
            .save(entry, &target.id, &target.name, link.code.is_some())
            .await
    }
    /// 只读查询单项转存任务。成功后仍应核实目标目录和新对象。
    pub async fn share_save_status(self, task: &str) -> Result<SaveStatus, ClientError> {
        if task.is_empty() {
            return Err(ShareError::SelectionInvalid.error());
        }
        self.shares().query_save(task).await
    }
}
