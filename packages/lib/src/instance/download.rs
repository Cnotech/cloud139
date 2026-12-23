use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::stream::{OpenFileOptions, OpenedFile};
use crate::services::download::{self, DownloadOptions};
use crate::utils::remote_path;
use std::path::Path;

impl PersonalDrive<'_> {
    /// 在请求下载直链前检查路径是否合法且不指向根目录，不访问云端。
    pub fn validate_download_url_path(remote: &str) -> Result<(), ClientError> {
        remote_path::non_root(remote).map(|_| ())
    }

    /// 获取单个云端文件的下载直链，不请求文件内容。链接可能包含临时签名，请勿记录到日志。
    pub async fn download_url(self, remote: &str) -> Result<String, ClientError> {
        let remote = remote_path::non_root(remote)?;
        download::download_url(self.client.config(), &self.client.http, &remote).await
    }

    /// 同 [`Self::download_url`]，按文件 ID 取直链，跳过路径查找。目录没有直链。
    pub async fn download_url_by_id(self, id: &crate::FileId) -> Result<String, ClientError> {
        download::download_url_by_id(self.client.config(), &self.client.http, id).await
    }

    /// 按需读取整个云端文件。不会落盘，读取进度由流的消费者管理。
    pub async fn open_file(self, remote: &str) -> Result<OpenedFile, ClientError> {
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
    pub async fn open_file_with_options(
        self,
        remote: &str,
        options: OpenFileOptions,
    ) -> Result<OpenedFile, ClientError> {
        let remote = remote_path::non_root(remote)?;
        options.validate()?;
        download::open_file(self.client.config(), &self.client.http, &remote, options).await
    }

    /// 使用同一账号下从列表或元数据取得的文件标识打开文件，跳过路径查找。
    pub async fn open_file_by_id(
        self,
        id: &crate::FileId,
        options: OpenFileOptions,
    ) -> Result<OpenedFile, ClientError> {
        options.validate()?;
        download::open_file_by_id(self.client.config(), &self.client.http, id, options).await
    }

    /// 将单个云端文件下载到指定位置，成功后替换已有的可写同名文件。
    pub async fn download(self, remote: &str, local: impl AsRef<Path>) -> Result<(), ClientError> {
        let options = DownloadOptions {
            local_path: Some(local.as_ref()),
            ..DownloadOptions::default()
        };
        self.download_with_options(remote, options).await
    }

    /// 下载云端文件或目录至本地，可指定路径或根据云端路径推导。
    ///
    /// 递归下载保留空目录，失败前已完成的条目会保留。
    pub async fn download_with_options(
        self,
        remote: &str,
        options: DownloadOptions<'_>,
    ) -> Result<(), ClientError> {
        self.download_with_destination(remote, options)
            .await
            .map(|_| ())
    }

    /// 下载并返回实际保存的文件路径或目录路径。
    pub async fn download_with_destination(
        self,
        remote: &str,
        options: DownloadOptions<'_>,
    ) -> Result<std::path::PathBuf, ClientError> {
        download::download_path(
            self.client.config(),
            &self.client.http,
            remote,
            options,
            self.client.progress_factory(),
        )
        .await
    }
}
