use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::{EntryRef, Target};
use crate::models::stream::{OpenFileOptions, OpenedFile};
use crate::services::download::{self, DownloadOptions, stream};
use std::path::Path;

impl PersonalDrive<'_> {
    /// 获取单个云端文件的下载直链，不请求文件内容。链接可能包含临时签名，请勿记录到日志。
    pub async fn download_url<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
    ) -> Result<String, ClientError> {
        let remote = Target::non_root(remote.into())?;
        stream::download_url(self.client.config(), &self.client.http, remote).await
    }

    /// 按需读取整个云端文件。不会落盘，读取进度由流的消费者管理。
    pub async fn open_file<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
    ) -> Result<OpenedFile, ClientError> {
        self.open_file_with_options(remote, OpenFileOptions::default())
            .await
    }

    /// 打开文件的一段或全部内容。云端忽略区间时返回整文件，转发前请检查
    /// [`OpenedFile::content_range`]。目录和根路径不能打开。
    ///
    /// ```no_run
    /// # async fn example(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// use cloud139::OpenFileOptions;
    /// use futures_util::StreamExt;
    ///
    /// let options = OpenFileOptions::range(2..=5);
    /// let mut file = cloud.open_file_with_options("/example.bin", options).await?;
    /// if let Some(range) = file.content_range() {
    ///     println!("实际区间 {} 到 {}", range.start, range.end);
    ///     while let Some(chunk) = file.next().await {
    ///         println!("收到 {} 字节", chunk?.len());
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn open_file_with_options<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
        options: OpenFileOptions,
    ) -> Result<OpenedFile, ClientError> {
        let remote = Target::non_root(remote.into())?;
        options.validate()?;
        stream::open_file(self.client.config(), &self.client.http, remote, options).await
    }

    /// 将单个云端文件下载到指定位置，成功后替换已有的可写同名文件。
    pub async fn download<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
        local: impl AsRef<Path>,
    ) -> Result<(), ClientError> {
        let options = DownloadOptions {
            local_path: Some(local.as_ref()),
            ..DownloadOptions::default()
        };
        self.download_with_options(remote, options).await
    }

    /// 下载云端文件或目录至本地，可指定路径或根据云端路径推导。
    ///
    /// 按 ID 下载单个文件时，未指定本地文件名则使用下载响应中的文件名，缺失或不安全时返回错误。
    /// 递归下载保留空目录，失败前已完成的条目会保留。
    pub async fn download_with_options<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
        options: DownloadOptions<'_>,
    ) -> Result<(), ClientError> {
        self.download_with_destination(remote, options)
            .await
            .map(|_| ())
    }

    /// 下载并返回实际保存的文件路径或目录路径。
    pub async fn download_with_destination<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
        options: DownloadOptions<'_>,
    ) -> Result<std::path::PathBuf, ClientError> {
        download::download(
            self.client.config(),
            &self.client.http,
            Target::new(remote.into())?,
            options,
            self.client.progress_factory(),
        )
        .await
    }
}
