use super::PersonalDrive;
use crate::error::ClientError;
use crate::models::entry::{EntryRef, Target};
use crate::models::stream::{OpenFileOptions, OpenedFile};
use crate::services::download::{self, DownloadOptions, stream};
use std::path::{Path, PathBuf};

impl PersonalDrive<'_> {
    /// 获取单个云端文件的下载直链，不请求文件内容。链接可能包含临时签名，请勿记录到日志。
    ///
    /// # 条目定位
    /// 优先传 ID 或条目，已有 ID 时不查路径，也不复核路径是否匹配。 详见 [crate::EntryRef]。
    pub async fn download_url<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
    ) -> Result<String, ClientError> {
        let remote = Target::non_root(remote.into())?;
        stream::download_url(self.client.config(), &self.client.http, remote).await
    }

    /// 按需读取整个云端文件。不会落盘，读取进度由流的消费者管理。
    ///
    /// # 条目定位
    /// 优先传 ID 或条目，已有 ID 时不查路径，也不复核路径是否匹配。 详见 [crate::EntryRef]。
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
    /// use cloud139::download::OpenFileOptions;
    /// use futures_util::StreamExt;
    ///
    /// let options = OpenFileOptions::range(2..=5);
    /// let mut file = cloud.open_file_with_options("/example.bin", options).await?;
    /// if let Some(range) = file.content_range() {
    ///     println!("实际区间 {} 到 {}", range.start, range.end);
    ///     while let Some(chunk) = file.next().await {
    ///         println!("收到 {} 字节", chunk?.len());
    ///     }
    /// } else {
    ///     // 服务器忽略了 Range。丢弃整文件响应，避免从错误偏移续传。
    ///     drop(file);
    /// }
    /// # Ok(()) }
    /// ```
    ///
    /// # 条目定位
    /// 优先传 ID 或条目，已有 ID 时不查路径，也不复核路径是否匹配。 详见 [crate::EntryRef]。
    pub async fn open_file_with_options<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
        options: OpenFileOptions,
    ) -> Result<OpenedFile, ClientError> {
        let remote = Target::non_root(remote.into())?;
        options.validate()?;
        stream::open_file(self.client.config(), &self.client.http, remote, options).await
    }

    /// 将单个云端文件下载到指定位置，返回实际本地路径。目标文件已存在时拒绝覆盖。
    /// 如需替换，请通过 [`Self::download_with_options`] 指定 [`crate::download::DownloadConflict`]。
    ///
    /// # 条目定位
    /// 单文件优先传 ID 或条目，直接取链接。递归时仅给 ID 会逐层查询父目录。详见 [crate::EntryRef]。
    pub async fn download<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
        local: impl AsRef<Path>,
    ) -> Result<PathBuf, ClientError> {
        let options = DownloadOptions {
            local_path: Some(local.as_ref()),
            ..DownloadOptions::default()
        };
        self.download_with_options(remote, options).await
    }

    /// 下载云端文件或目录，返回指定或推导出的实际本地路径。
    ///
    /// 按 ID 下载单个文件时，未指定本地文件名则使用下载响应中的文件名，缺失或不安全时返回错误。
    /// 递归下载保留空目录，失败前已完成的条目会保留。
    ///
    /// # 条目定位
    /// 单文件优先传 ID 或条目，直接取链接。递归时仅给 ID 会逐层查询父目录。详见 [crate::EntryRef]。
    ///
    /// 默认拒绝覆盖。已确认精确落点时用 `with_exact_path`，传入目录用 `with_directory`。
    /// 自动模式会在已有目录或以分隔符结尾的路径下追加一次源名称。根目录使用 `download`。
    /// 以 ID 下载时，若响应缺少有效文件名，只能保存到明确的文件路径。
    /// 只有确实愿意覆盖任意当前版本时才用 `Overwrite`。受管下载禁止此选项。
    ///
    /// ```no_run
    /// # async fn save(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// use cloud139::download::{DownloadConflict, DownloadOptions, FileVersion};
    /// let local = std::path::Path::new("notes.txt");
    /// let options = DownloadOptions::default().with_exact_path(local);
    /// let saved = cloud.download_with_options("/notes.txt", options).await?;
    /// let approved = FileVersion::read(&saved).await?;
    /// // 在这里展示并确认本地版本。确认后只替换该版本。
    /// let replace = options.with_conflict(DownloadConflict::ReplaceIfUnchanged(&approved));
    /// cloud.download_with_options("/updated.txt", replace).await?;
    /// # Ok(()) }
    /// ```
    ///
    /// 条件替换在发布前复核文件身份和 SHA-256。失败后重新读取并确认版本，
    /// 不要自动放宽策略。复核与最终重命名之间存在竞争窗口，避免同时写入同一路径。
    pub async fn download_with_options<'r>(
        self,
        remote: impl Into<EntryRef<'r>> + Send,
        options: DownloadOptions<'_>,
    ) -> Result<PathBuf, ClientError> {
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
