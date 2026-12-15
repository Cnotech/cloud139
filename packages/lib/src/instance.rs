use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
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
use bytes::Bytes;
use futures_util::Stream;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

/// 可重复执行个人云操作，复用 HTTP 连接及可选的传输进度工厂。
pub struct Cloud139 {
    config: PersonalConfig<Config>,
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
    /// 校验存储类型并创建 HTTP 客户端。调用云端操作时验证凭据。
    pub fn new(config: Config) -> Result<Self, ClientError> {
        Ok(Self {
            config: PersonalConfig::new(config)?,
            http: HttpClientWrapper::new()?,
            progress: None,
        })
    }

    /// 为此客户端绑定工厂。每个传输文件都会获得独立的进度对象。
    pub fn with_progress(
        mut self,
        make: impl Fn(&str, u64) -> Option<Progress> + Send + Sync + 'static,
    ) -> Self {
        self.progress = Some(Arc::new(make));
        self
    }

    /// 列出指定目录的第一页，最多返回 100 个条目。
    ///
    /// 为计算条目总数，会读取服务端的所有分页。
    pub async fn list(&self, path: &str) -> Result<ListResult, ClientError> {
        self.list_with_options(path, ListOptions::default()).await
    }

    /// 返回指定目录的一页直属条目，并遍历服务端分页以计算条目总数。
    pub async fn list_with_options(
        &self,
        path: &str,
        options: ListOptions,
    ) -> Result<ListResult, ClientError> {
        list::list_personal(self.config.as_ref(), &self.http, path, options).await
    }

    /// 递归列出指定目录及各子目录的所有条目，按目录分组，包含空目录。
    pub async fn list_recursive(&self, root: &str) -> Result<Vec<ListResult>, ClientError> {
        list::list_recursive(self.config.as_ref(), &self.http, root).await
    }

    /// 将文件或目录上传到云端目录，遇到同名文件时返回错误。
    pub async fn upload(&self, local: impl AsRef<Path>, remote: &str) -> Result<(), ClientError> {
        self.upload_with_options(local, remote, UploadOptions::default())
            .await
    }

    /// 将文件或目录上传到云端目录。
    ///
    /// 上传目录时，单个文件失败后仍会处理其余文件。已完成的条目会保留。
    pub async fn upload_with_options(
        &self,
        local: impl AsRef<Path>,
        remote: &str,
        options: UploadOptions,
    ) -> Result<(), ClientError> {
        upload::upload_path(
            self.config.as_ref(),
            &self.http,
            local.as_ref(),
            remote,
            options,
            self.progress_factory(),
        )
        .await
    }

    /// 将单个云端文件下载到指定位置，成功后替换已有的可写同名文件。
    pub async fn download(&self, remote: &str, local: impl AsRef<Path>) -> Result<(), ClientError> {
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
        &self,
        remote: &str,
        options: DownloadOptions<'_>,
    ) -> Result<(), ClientError> {
        download::download_path(
            self.config.as_ref(),
            &self.http,
            remote,
            options,
            self.progress_factory(),
        )
        .await
    }

    /// 扫描并按请求执行同步。部分操作失败时，结果中的失败数可能大于零。
    pub async fn sync(&self, request: SyncRequest) -> Result<SyncOutcome, ClientError> {
        self.plan_sync(request).await?.execute().await
    }

    /// 生成可预览的同步计划，执行时使用此客户端的传输连接和进度工厂。
    pub async fn plan_sync(&self, request: SyncRequest) -> Result<SyncPlan, ClientError> {
        self.plan_sync_with_options(request, SyncPlanOptions::default())
            .await
    }

    /// 生成同步计划，可在执行结果中记录文件路径明细。
    pub async fn plan_sync_with_options(
        &self,
        request: SyncRequest,
        options: SyncPlanOptions,
    ) -> Result<SyncPlan, ClientError> {
        request
            .plan(
                self.config.clone(),
                self.http.clone(),
                options,
                self.progress.clone(),
            )
            .await
    }

    /// 创建单级云端目录。父目录须已存在，目标目录须尚未创建。
    pub async fn mkdir(&self, path: &str) -> Result<(), ClientError> {
        mkdir::mkdir(self.config.as_ref(), &self.http, path, MkdirMode::Single).await
    }

    /// 创建云端目录及缺失的父目录。目标目录已存在时也视为成功。
    pub async fn mkdir_all(&self, path: &str) -> Result<(), ClientError> {
        mkdir::mkdir(self.config.as_ref(), &self.http, path, MkdirMode::Parents).await
    }

    /// 不发送请求，检查移除路径是否合法且不指向云端根目录。
    pub fn validate_remove_path(path: &str) -> Result<(), ClientError> {
        remote_path::non_root(path).map(|_| ())
    }

    /// 将云端文件移入回收站。
    pub async fn remove(&self, path: &str) -> Result<(), ClientError> {
        self.remove_with_options(path, RemoveOptions::default())
            .await
    }

    /// 将文件或目录移入回收站。移除目录要求显式启用递归。
    pub async fn remove_with_options(
        &self,
        path: &str,
        options: RemoveOptions,
    ) -> Result<(), ClientError> {
        delete::remove(self.config.as_ref(), &self.http, path, options.recursive).await
    }

    /// 提交云端批量复制任务，遇到同名条目时返回错误。
    pub async fn copy(&self, sources: &[String], target: &str) -> Result<(), ClientError> {
        self.copy_with_options(sources, target, ConflictOptions::default())
            .await
    }

    /// 提交云端批量复制任务。成功表示服务端已接受任务。
    pub async fn copy_with_options(
        &self,
        sources: &[String],
        target: &str,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        directory::transfer(
            self.config.as_ref(),
            &self.http,
            sources,
            target,
            options.allow_file_conflict,
            false,
        )
        .await
    }

    /// 提交云端批量移动任务，遇到同名条目时返回错误。
    pub async fn move_entries(&self, sources: &[String], target: &str) -> Result<(), ClientError> {
        self.move_entries_with_options(sources, target, ConflictOptions::default())
            .await
    }

    /// 提交云端批量移动任务。成功表示服务端已接受任务。
    pub async fn move_entries_with_options(
        &self,
        sources: &[String],
        target: &str,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        directory::transfer(
            self.config.as_ref(),
            &self.http,
            sources,
            target,
            options.allow_file_conflict,
            true,
        )
        .await
    }

    /// 在原目录中重命名云端文件或目录。目标是单个名称。
    pub async fn rename(&self, source: &str, target: &str) -> Result<(), ClientError> {
        self.rename_with_options(source, target, ConflictOptions::default())
            .await
    }

    /// 在原目录中重命名云端文件或目录，可允许同名文件冲突。
    pub async fn rename_with_options(
        &self,
        source: &str,
        target: &str,
        options: ConflictOptions,
    ) -> Result<(), ClientError> {
        rename::rename(
            self.config.as_ref(),
            &self.http,
            source,
            target,
            options.allow_file_conflict,
        )
        .await
    }

    /// 解析云端文件并打开下载流；`range` 为闭区间 `(start, end)`，`None` 为整文件。
    ///
    /// 只能打开文件；目录、不存在的路径返回错误。流按需从 CDN 拉取，不落盘。
    pub async fn open_file(
        &self,
        remote: &str,
        range: Option<(u64, u64)>,
    ) -> Result<OpenedFile, ClientError> {
        download::open_file_stream(self.config.as_ref(), &self.http, remote, range).await
    }

    fn progress_factory(&self) -> Option<&ProgressFactory<'_>> {
        self.progress
            .as_deref()
            .map(|make| make as &ProgressFactory<'_>)
    }
}

/// 已打开的云端下载流，调用方可边下边传，不必先落盘。
pub struct OpenedFile {
    /// 本次响应体的字节数：整文件即文件大小，分段即该段长度。
    pub content_length: u64,
    /// 云端是否按请求返回了分段（206）。请求了 `range` 却为 `false`，
    /// 表示云端忽略了 Range、返回了整文件。
    pub partial: bool,
    /// 下载流；错误信息不含带签名的下载 URL。
    pub body: Pin<Box<dyn Stream<Item = Result<Bytes, ClientError>> + Send>>,
}
