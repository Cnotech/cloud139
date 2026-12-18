mod trash;

use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::stream::{OpenFileOptions, OpenedFile};
use crate::progress::{Progress, ProgressFactory, SharedProgressFactory};
use crate::services::{
    delete, directory, download,
    download::DownloadOptions,
    list::{self, ListOptions, ListResult},
    mkdir::{self, MkdirMode},
    rename,
    sync::plan::{SyncOutcome, SyncPlan, SyncPlanOptions, SyncRequest},
    upload,
};
use crate::utils::remote_path;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// 客户端构造器。普通请求使用读取超时，上传分片单独按传输活动计时。
#[must_use]
pub struct Cloud139Builder {
    config: Config,
    connect: Duration,
    read: Duration,
}

impl Cloud139Builder {
    /// 设置连接超时，默认 10 秒。
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect = timeout;
        self
    }
    /// 设置两次读取之间的超时，默认 30 秒。
    pub fn read_timeout(mut self, timeout: Duration) -> Self {
        self.read = timeout;
        self
    }
    /// 校验配置并创建客户端。超时不能为零。
    pub fn build(self) -> Result<Cloud139, ClientError> {
        let config = Arc::new(PersonalConfig::new(self.config)?);
        if self.connect.is_zero() || self.read.is_zero() {
            return Err(crate::error::invalid("连接和读取超时必须大于零"));
        }
        Ok(Cloud139 {
            config,
            http: HttpClientWrapper::with_timeouts(self.connect, self.read)?,
            progress: None,
        })
    }
}

/// 账号客户端。克隆时共享已校验的配置、HTTP 连接池和进度工厂。
/// 通过 [`Cloud139::personal`] 访问个人云。
#[derive(Clone)]
pub struct Cloud139 {
    config: Arc<PersonalConfig<Config>>,
    http: HttpClientWrapper,
    progress: Option<SharedProgressFactory>,
}

/// 上传目录的布局和同名文件处理方式。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct UploadOptions {
    /// 允许云端为同名新文件分配名称。云端同名目录会报错。
    pub force: bool,
    /// 上传目录时只包含目录下的条目。默认也包含源目录本身。
    pub contents_only: bool,
}

/// 复制、移动和重命名遇到同名条目时的处理方式。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct ConflictOptions {
    /// 同名双方都是文件时允许提交操作。涉及目录的冲突会报错。
    pub allow_file_conflict: bool,
}

impl ConflictOptions {
    /// 允许在文件同名时提交操作。
    pub fn allow_file_conflict() -> Self {
        Self {
            allow_file_conflict: true,
        }
    }
}

/// 将云端条目移入回收站时的选项。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct RemoveOptions {
    /// 允许将目录及其内容一并移入回收站。
    pub recursive: bool,
}

impl RemoveOptions {
    /// 允许递归移除目录。
    pub fn recursive() -> Self {
        Self { recursive: true }
    }
}

impl Cloud139 {
    fn config(&self) -> PersonalConfig<&Config> {
        self.config.as_ref().as_ref()
    }

    /// 校验存储类型并创建 HTTP 客户端。调用云端操作时验证凭据。
    pub fn new(config: Config) -> Result<Self, ClientError> {
        Self::builder(config).build()
    }

    /// 自定义连接及读取超时。克隆客户端会共享配置和连接池。
    pub fn builder(config: Config) -> Cloud139Builder {
        Cloud139Builder {
            config,
            connect: Duration::from_secs(10),
            read: Duration::from_secs(30),
        }
    }

    /// 为此客户端绑定工厂。每个传输文件都会获得独立的进度对象。
    #[must_use]
    pub fn with_progress(
        mut self,
        make: impl Fn(&str, u64) -> Option<Progress> + Send + Sync + 'static,
    ) -> Self {
        self.progress = Some(Arc::new(make));
        self
    }

    /// 借用此账号的个人云，无需重复校验配置或创建连接池。
    pub fn personal(&self) -> PersonalDrive<'_> {
        PersonalDrive { client: self }
    }

    fn progress_factory(&self) -> Option<&ProgressFactory<'_>> {
        self.progress
            .as_deref()
            .map(|make| make as &ProgressFactory<'_>)
    }
}

/// 个人云的文件、目录和同步操作。借用 [`Cloud139`]，可以直接复制。
///
/// 跨任务使用时，将账号客户端的克隆移入任务，再调用 [`Cloud139::personal`]。
#[derive(Clone, Copy)]
pub struct PersonalDrive<'a> {
    client: &'a Cloud139,
}

impl<'a> PersonalDrive<'a> {
    /// 列出指定目录的第一页，最多返回 100 个条目。
    ///
    /// 为计算条目总数，会读取服务端的所有分页。
    pub async fn list(self, path: &str) -> Result<ListResult, ClientError> {
        self.list_with_options(path, ListOptions::default()).await
    }

    /// 返回指定目录的一页直属条目，并遍历服务端分页以计算条目总数。
    pub async fn list_with_options(
        self,
        path: &str,
        options: ListOptions,
    ) -> Result<ListResult, ClientError> {
        list::list_personal(self.client.config(), &self.client.http, path, options).await
    }

    /// 按需分页，不扫描整个目录计算总数。每页大小须为正数，实际条数由服务端决定。
    ///
    /// ```no_run
    /// # async fn example(cloud: cloud139::PersonalDrive<'_>) -> Result<(), cloud139::ClientError> {
    /// let mut pages = cloud.list_pages("/", 100, cloud139::ThumbnailMode::None).await?;
    /// while let Some(items) = pages.next_page().await? {
    ///     for item in items {
    ///         println!("{}", item.name);
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn list_pages(
        self,
        path: &str,
        page_size: i32,
        thumbnails: crate::ThumbnailMode,
    ) -> Result<list::ListPages<'a>, ClientError> {
        let path = remote_path::normalize(path)?;
        list::ListPages::new(
            self.client.config(),
            &self.client.http,
            &path,
            page_size,
            thumbnails,
        )
        .await
    }

    /// 查询文件或目录元数据。根目录返回不含文件标识的目录条目。
    pub async fn metadata(self, remote: &str) -> Result<crate::FileItem, ClientError> {
        list::metadata(self.client.config(), &self.client.http, remote).await
    }

    /// 递归列出指定目录及各子目录的所有条目，按目录分组，包含空目录。
    pub async fn list_recursive(self, root: &str) -> Result<Vec<ListResult>, ClientError> {
        list::list_recursive(self.client.config(), &self.client.http, root).await
    }

    /// 将文件或目录上传到云端目录，遇到同名文件时返回错误。
    pub async fn upload(self, local: impl AsRef<Path>, remote: &str) -> Result<(), ClientError> {
        self.upload_with_options(local, remote, UploadOptions::default())
            .await
    }

    /// 将文件或目录上传到云端目录。
    ///
    /// 上传目录时，单个文件失败后仍会处理其余文件。已完成的条目会保留。
    pub async fn upload_with_options(
        self,
        local: impl AsRef<Path>,
        remote: &str,
        options: UploadOptions,
    ) -> Result<(), ClientError> {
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
        download::download_path(
            self.client.config(),
            &self.client.http,
            remote,
            options,
            self.client.progress_factory(),
        )
        .await
    }

    /// 扫描并按请求执行同步。部分操作失败时，结果中的失败数可能大于零。
    pub async fn sync(self, request: SyncRequest) -> Result<SyncOutcome, ClientError> {
        self.plan_sync(request).await?.execute().await
    }

    /// 生成可预览的同步计划，执行时使用此客户端的传输连接和进度工厂。
    pub async fn plan_sync(self, request: SyncRequest) -> Result<SyncPlan, ClientError> {
        self.plan_sync_with_options(request, SyncPlanOptions::default())
            .await
    }

    /// 生成同步计划，可在执行结果中记录文件路径明细。
    pub async fn plan_sync_with_options(
        self,
        request: SyncRequest,
        options: SyncPlanOptions,
    ) -> Result<SyncPlan, ClientError> {
        request
            .plan(
                (*self.client.config).clone(),
                self.client.http.clone(),
                options,
                self.client.progress.clone(),
            )
            .await
    }

    /// 创建单级云端目录。父目录须已存在，目标目录须尚未创建。
    pub async fn mkdir(self, path: &str) -> Result<(), ClientError> {
        mkdir::mkdir(
            self.client.config(),
            &self.client.http,
            path,
            MkdirMode::Single,
        )
        .await
    }

    /// 创建云端目录及缺失的父目录。目标目录已存在时也视为成功。
    pub async fn mkdir_all(self, path: &str) -> Result<(), ClientError> {
        mkdir::mkdir(
            self.client.config(),
            &self.client.http,
            path,
            MkdirMode::Parents,
        )
        .await
    }

    /// 不发送请求，检查移除路径是否合法且不指向云端根目录。
    pub fn validate_remove_path(path: &str) -> Result<(), ClientError> {
        remote_path::non_root(path).map(|_| ())
    }

    /// 将云端文件移入回收站。
    pub async fn remove(self, path: &str) -> Result<(), ClientError> {
        self.remove_with_options(path, RemoveOptions::default())
            .await
    }

    /// 将文件或目录移入回收站。移除目录要求显式启用递归。
    pub async fn remove_with_options(
        self,
        path: &str,
        options: RemoveOptions,
    ) -> Result<(), ClientError> {
        delete::remove(
            self.client.config(),
            &self.client.http,
            path,
            options.recursive,
        )
        .await
    }

    /// 提交云端批量复制任务，遇到同名条目时返回错误。
    pub async fn copy(self, sources: &[String], target: &str) -> Result<(), ClientError> {
        self.copy_with_options(sources, target, ConflictOptions::default())
            .await
    }

    /// 提交云端批量复制任务。成功表示服务端已接受任务。
    pub async fn copy_with_options(
        self,
        sources: &[String],
        target: &str,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        directory::transfer(
            self.client.config(),
            &self.client.http,
            sources,
            target,
            options.allow_file_conflict,
            false,
        )
        .await
    }

    /// 提交云端批量移动任务，遇到同名条目时返回错误。
    pub async fn move_entries(self, sources: &[String], target: &str) -> Result<(), ClientError> {
        self.move_entries_with_options(sources, target, ConflictOptions::default())
            .await
    }

    /// 提交云端批量移动任务。成功表示服务端已接受任务。
    pub async fn move_entries_with_options(
        self,
        sources: &[String],
        target: &str,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        directory::transfer(
            self.client.config(),
            &self.client.http,
            sources,
            target,
            options.allow_file_conflict,
            true,
        )
        .await
    }

    /// 在原目录中重命名云端文件或目录。目标是单个名称。
    pub async fn rename(self, source: &str, target: &str) -> Result<(), ClientError> {
        self.rename_with_options(source, target, ConflictOptions::default())
            .await
    }

    /// 在原目录中重命名云端文件或目录，可允许同名文件冲突。
    pub async fn rename_with_options(
        self,
        source: &str,
        target: &str,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        rename::rename(
            self.client.config(),
            &self.client.http,
            source,
            target,
            options.allow_file_conflict,
        )
        .await
    }
}
