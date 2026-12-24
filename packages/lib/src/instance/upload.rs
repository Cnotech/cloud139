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
    ///
    /// ```no_run
    /// # async fn example(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// let data = b"abc";
    /// let sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    /// cloud.upload_stream("/example.txt", data.as_slice(), 3, sha256, Default::default()).await?;
    /// # Ok(()) }
    /// ```
    pub async fn upload_stream(
        self,
        remote: &str,
        reader: impl tokio::io::AsyncRead + Send + Unpin,
        size: u64,
        sha256: &str,
        conflict: ConflictPolicy,
    ) -> Result<(), ClientError> {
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

impl PersonalDrive<'_> {
    /// 用临时上传和旧文件备份替换指定云端普通文件。
    /// 只有当前目标仍具有预览时的标识、名称和摘要才授权替换。
    pub async fn replace_uploaded_file(
        self,
        local: &Path,
        target: &str,
        expected_id: &str,
        expected_sha256: &str,
    ) -> Result<String, ClientError> {
        let size = upload::upload_size(local).await? as u64;
        let progress = self
            .client
            .progress_factory()
            .and_then(|make| make(target, size));
        let result = crate::services::sync::publish::replace_confirmed_file(
            self.client.config(),
            &self.client.http,
            local,
            target,
            expected_id,
            expected_sha256,
            progress.clone(),
        )
        .await;
        crate::progress::complete_progress(progress.as_ref(), result.is_ok());
        result
    }
}
