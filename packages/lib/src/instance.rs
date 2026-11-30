use crate::config::Config;
use crate::error::ClientError;
use crate::progress::{Progress, ProgressFactory, SharedProgressFactory};
use crate::services::{
    delete, directory, download, list, mkdir, rename,
    sync::plan::{SyncOutcome, SyncPlan, SyncRequest},
    upload,
};
use anyhow::Result;
use std::sync::Arc;

/// 持有账号配置和可选进度工厂，可重复执行个人云操作。
pub struct Cloud139 {
    config: Config,
    progress: Option<SharedProgressFactory>,
}

/// 上传时如何处理同名文件。
#[derive(Clone, Copy, Debug, Default)]
pub struct UploadOptions {
    /// 允许云端为新文件分配名称，云端同名目录仍会报错。
    pub force: bool,
}

/// 下载的保存位置和目录处理方式。
#[derive(Clone, Copy, Debug, Default)]
pub struct DownloadOptions<'a> {
    /// 本地保存位置，省略时根据云端路径推导文件名。
    pub local_path: Option<&'a str>,
    /// 允许递归下载目录。
    pub recursive: bool,
}

impl Cloud139 {
    /// 使用个人云配置创建客户端。
    pub fn new(config: Config) -> Result<Self, ClientError> {
        config.require_personal()?;
        Ok(Self {
            config,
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
    pub async fn list(&self, path: &str) -> Result<list::ListResult> {
        self.list_with_options(list::ListOptions {
            path,
            page: 1,
            page_size: 100,
        })
        .await
    }

    /// 按指定页码和大小列出目录条目。
    pub async fn list_with_options<'a>(
        &self,
        options: impl Into<list::ListOptions<'a>>,
    ) -> Result<list::ListResult> {
        list::list(&self.config, options).await
    }

    /// 递归列出指定目录及各子目录的条目。
    pub async fn list_recursive(&self, root: &str) -> Result<Vec<list::ListResult>> {
        list::list_recursive(&self.config, root).await
    }

    /// 将文件或目录上传到云端目录，同名文件会导致失败。
    pub async fn upload(&self, local: &str, remote: &str) -> Result<()> {
        self.upload_with_options(local, remote, UploadOptions::default())
            .await
    }

    /// 将文件或目录上传到云端目录，使用指定的同名文件处理规则。
    pub async fn upload_with_options(
        &self,
        local: &str,
        remote: &str,
        options: UploadOptions,
    ) -> Result<()> {
        match self.progress_factory() {
            Some(make) => {
                upload::upload_path_with_progress(&self.config, local, remote, options.force, make)
                    .await
            }
            None => {
                upload::upload_path(&self.config, local, remote, options.force, |_, _| None).await
            }
        }
    }

    /// 将单个云端文件下载到指定位置。
    pub async fn download(&self, remote: &str, local: &str) -> Result<()> {
        self.download_with_options(
            remote,
            DownloadOptions {
                local_path: Some(local),
                recursive: false,
            },
        )
        .await
    }

    /// 下载云端文件或目录，使用指定的保存位置和递归选项。
    pub async fn download_with_options(
        &self,
        remote: &str,
        options: DownloadOptions<'_>,
    ) -> Result<()> {
        download::download_path_with_progress(
            &self.config,
            remote,
            &options.local_path.map(str::to_owned),
            options.recursive,
            self.progress_factory(),
        )
        .await
    }

    /// 扫描并执行同步，使用此客户端的进度工厂。
    pub async fn sync(&self, request: SyncRequest) -> Result<SyncOutcome> {
        self.plan_sync(request, false).await?.execute().await
    }

    /// 生成可供预览的同步计划，计划执行时使用此客户端的进度工厂。
    pub async fn plan_sync(&self, request: SyncRequest, track_paths: bool) -> Result<SyncPlan> {
        let plan = request.plan(self.config.clone(), track_paths).await?;
        Ok(plan.with_progress(self.progress.clone()))
    }

    /// 创建云端目录。
    pub async fn mkdir(&self, path: &str, mode: mkdir::MkdirMode) -> Result<(), ClientError> {
        mkdir::mkdir(&self.config, path, mode).await
    }

    /// 将云端条目移到回收站。
    pub async fn remove(&self, path: &str, recursive: bool) -> Result<()> {
        delete::delete(&self.config, path, recursive).await
    }

    /// 提交云端批量复制任务。
    pub async fn copy(
        &self,
        sources: &[String],
        target: &str,
        force: bool,
    ) -> Result<(), ClientError> {
        directory::cp(&self.config, sources, target, force).await
    }

    /// 提交云端批量移动任务。
    pub async fn move_entries(
        &self,
        sources: &[String],
        target: &str,
        force: bool,
    ) -> Result<(), ClientError> {
        directory::mv(&self.config, sources, target, force).await
    }

    /// 重命名云端文件或目录。
    pub async fn rename(&self, source: &str, target: &str, force: bool) -> Result<(), ClientError> {
        rename::rename(&self.config, source, target, force).await
    }

    fn progress_factory(&self) -> Option<&ProgressFactory<'_>> {
        self.progress
            .as_deref()
            .map(|make| make as &ProgressFactory<'_>)
    }
}
