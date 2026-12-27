use super::PersonalDrive;
use crate::error::ClientError;
use crate::services::conflict::ConflictPolicy;
use crate::services::upload::{self, UploadOptions};
use std::path::Path;

impl PersonalDrive<'_> {
    /// 上传文件或目录并返回实际云端路径。单文件可指定云端文件名，遇到同名文件时返回错误。
    pub async fn upload(
        self,
        local: impl AsRef<Path>,
        remote: &str,
    ) -> Result<String, ClientError> {
        self.upload_with_options(local, remote, UploadOptions::default())
            .await
    }

    /// 上传文件或目录，返回云端确认的文件路径或目标根目录。
    ///
    /// 单文件上传到已有目录时保留本地文件名，末尾的 `/` 表示目标必须是已有目录。
    /// 其他目标按文件路径处理，父目录必须存在。上传目录时目标始终按目录处理。
    /// 上传目录时，单个文件失败后仍会处理其余文件。已完成的条目会保留。
    ///
    /// ## 保留同名文件与处理部分失败
    ///
    /// ```no_run
    /// # async fn upload(drive: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// use cloud139::{ClientErrorDetail, upload::{UploadConflict, UploadOptions}};
    /// let options = UploadOptions::default().with_conflict(UploadConflict::AllowFileConflict);
    /// let actual = drive.upload_with_options("a.txt", "/docs/", options).await?;
    /// let entry = drive.metadata(&actual).await?;
    /// if let Err(err) = drive.upload("photos", "/backup").await {
    ///     if let ClientErrorDetail::UploadIncomplete(partial) = err.detail() {
    ///         for failure in &partial.failures {
    ///             eprintln!("{} {:?} 重试 {} 次", failure.path, failure.error.kind(), failure.error.retries());
    ///         }
    ///     }
    ///     return Err(err);
    /// }
    /// # Ok(()) }
    /// ```
    ///
    /// ## 仅替换已确认的单个文件
    ///
    /// ```no_run
    /// # async fn replace(drive: cloud139::PersonalDrive<'_>) -> Result<(), Box<dyn std::error::Error>> {
    /// use cloud139::upload::{UploadOptions, UploadConflict, RemoteFileVersion};
    /// let old = drive.metadata("/docs/a.txt").await?;
    /// if !old.content_hash_algorithm.as_deref().is_some_and(|a| a.eq_ignore_ascii_case("SHA256")) {
    ///     return Err("缺少可信的 SHA-256，请重新核实内容".into());
    /// }
    /// let version = RemoteFileVersion::new(&old.id, old.content_hash.as_deref().ok_or("缺少摘要")?)?;
    /// let options = UploadOptions::default().with_conflict(UploadConflict::ReplaceIfUnchanged(version));
    /// let actual = drive.upload_with_options("edited.txt", "/docs/a.txt", options).await?;
    /// # Ok(()) }
    /// ```
    ///
    /// 条件替换先暂存内容，再备份旧文件并发布新文件，确认后回收备份。
    /// 中途失败时暂存或备份可能保留。先核实原路径和备份，再判断是否恢复或重新上传。
    pub async fn upload_with_options(
        self,
        local: impl AsRef<Path>,
        remote: &str,
        options: UploadOptions,
    ) -> Result<String, ClientError> {
        upload::upload_path(
            self.client.config(),
            &self.client.http,
            local.as_ref(),
            remote,
            options,
            self.client.progress_factory(),
        )
        .await
    }

    /// 将异步字节流上传到包含文件名的云端路径，父目录必须存在。
    ///
    /// 创建任务前需要可信的总字节数和 64 位十六进制 SHA-256。若服务端确认秒传，
    /// 将直接采用该摘要对应的内容，可能不读取输入。普通上传在最后一片提交前检查
    /// 长度、流结束和摘要。分片失败时重放内存中的当前片，无需落盘或回退输入。
    /// 默认每片 8 MiB，可通过配置调整，流式上传上限为每片 100 MiB。
    /// 返回文件 ID 和可选的实际路径。进度按文件报告，秒传可能没有正文传输进度。
    ///
    /// ```no_run
    /// # async fn example(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// let data = b"abc";
    /// let sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    /// let uploaded = cloud.upload_stream("/example.txt", data.as_slice(), 3, sha256, Default::default()).await?;
    /// let url = cloud.download_url(cloud139::EntryRef::Id(&uploaded.id)).await?;
    /// # Ok(()) }
    /// ```
    pub async fn upload_stream(
        self,
        remote: &str,
        reader: impl tokio::io::AsyncRead + Send + Unpin,
        size: u64,
        sha256: &str,
        conflict: ConflictPolicy,
    ) -> Result<upload::UploadedFile, ClientError> {
        upload::upload_stream(
            self.client.config(),
            &self.client.http,
            reader,
            upload::StreamUpload {
                remote,
                size,
                sha256,
                conflict,
            },
            self.client.progress_factory(),
        )
        .await
    }
}
