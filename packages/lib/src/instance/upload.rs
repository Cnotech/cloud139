use super::PersonalDrive;
use super::directory::ConflictOptions;
use crate::error::ClientError;
use crate::services::upload;
use std::path::Path;

/// 上传目录的布局和同名文件处理方式。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct UploadOptions {
    /// 允许云端为同名新文件分配名称。云端同名目录会报错。
    pub force: bool,
    /// 上传目录时只包含目录下的条目。默认也包含源目录本身。
    pub contents_only: bool,
}

impl PersonalDrive<'_> {
    /// 上传文件或目录。单文件可指定云端文件名，遇到同名文件时返回错误。
    pub async fn upload(self, local: impl AsRef<Path>, remote: &str) -> Result<(), ClientError> {
        self.upload_with_options(local, remote, UploadOptions::default())
            .await
    }

    /// 上传文件或目录到指定的云端路径。
    ///
    /// 单文件上传到已有目录时保留本地文件名，末尾的 `/` 表示目标必须是已有目录。
    /// 其他目标按文件路径处理，父目录必须存在。上传目录时目标始终按目录处理。
    /// 上传目录时，单个文件失败后仍会处理其余文件。已完成的条目会保留。
    pub async fn upload_with_options(
        self,
        local: impl AsRef<Path>,
        remote: &str,
        options: UploadOptions,
    ) -> Result<(), ClientError> {
        self.upload_with_destination(local, remote, options)
            .await
            .map(|_| ())
    }

    /// 按 [Self::upload_with_options] 的规则上传并返回云端确认的文件路径或目标根目录。
    pub async fn upload_with_destination(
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
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        upload::upload_stream(
            self.client.config(),
            &self.client.http,
            reader,
            upload::StreamUpload {
                remote,
                size,
                sha256,
                options,
            },
            self.client.progress_factory(),
        )
        .await
    }
}
