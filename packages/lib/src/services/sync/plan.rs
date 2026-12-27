use super::diff::{SyncDiff, SyncDiffOptions};
use super::executor::{MAX_JOBS, SyncExecuteOptions, execute_scanned_sync, summarize_actions};
use super::local::{LocalSyncScan, scan_local_source, scan_local_target};
use super::paths::{normalize_sync_endpoint, sync_direction};
use super::remote::SyncCloud;
use super::report::SyncReport;
use super::scan::{CloudSyncScan, scan_personal_cloud};
use super::verify::execute_verified_sync;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::sync_item::{
    SyncAction, SyncDirection, SyncEndpoint, SyncEntryKind, SyncSummary, SyncTarget,
};
use crate::progress::{ProgressFactory, SharedProgressFactory};
use crate::utils::path_filter::compile_exclude_patterns;
use glob::Pattern;
use std::time::Instant;

#[derive(Clone)]
pub(crate) struct ActionCallback(pub std::sync::Arc<dyn Fn(&SyncAction) + Send + Sync>);

impl std::fmt::Debug for ActionCallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ActionCallback")
    }
}

/// 同步扫描及执行选项。默认使用四个并发任务。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SyncOptions {
    /// 递归扫描子目录。
    pub recursive: bool,
    /// 从同步中排除的相对路径模式。
    pub exclude: Vec<String>,
    /// 仅预览操作。
    pub dry_run: bool,
    /// 同时传输的文件数。启用内容校验时须设为 1。
    pub jobs: usize,
    /// 普通同步时每个操作成功后的回调，不用于预览。
    pub(crate) on_action: Option<ActionCallback>,
    /// 删除目标端多余的条目。
    pub delete: bool,
    /// 允许递归上传时以本地文件替换已完整扫描的同名云端目录，默认拒绝。
    pub replace_directories: bool,
    /// 比对并修复目标端的文件内容，仅支持从本地同步到云端。
    pub verify: bool,
}

impl SyncOptions {
    /// 在普通同步中接收每个成功执行的操作。跳过、预览或校验时不会触发。
    #[must_use]
    pub fn with_action_callback(
        mut self,
        callback: impl Fn(&SyncAction) + Send + Sync + 'static,
    ) -> Self {
        self.on_action = Some(ActionCallback(std::sync::Arc::new(callback)));
        self
    }

    /// 设置是否递归。
    #[must_use]
    pub fn with_recursive(mut self, recursive: bool) -> Self {
        self.recursive = recursive;
        self
    }
    /// 设置排除的相对路径模式。
    #[must_use]
    pub fn with_exclude(mut self, exclude: Vec<String>) -> Self {
        self.exclude = exclude;
        self
    }
    /// 设置是否仅预览。
    #[must_use]
    pub fn with_dry_run(mut self, dry_run: bool) -> Self {
        self.dry_run = dry_run;
        self
    }
    /// 设置传输并发数。
    #[must_use]
    pub fn with_jobs(mut self, jobs: usize) -> Self {
        self.jobs = jobs;
        self
    }
    /// 设置是否删除目标端多余条目。
    #[must_use]
    pub fn with_delete(mut self, delete: bool) -> Self {
        self.delete = delete;
        self
    }
    /// 单独授权将同名云端目录连同内容移入回收站。与清理多余条目的选项相互独立。
    #[must_use]
    pub fn with_replace_directories(mut self, allow: bool) -> Self {
        self.replace_directories = allow;
        self
    }

    /// 设置是否校验内容，启用时需将并发数设为 1。
    #[must_use]
    pub fn with_verify(mut self, verify: bool) -> Self {
        self.verify = verify;
        self
    }
}

impl Default for SyncOptions {
    fn default() -> Self {
        Self {
            recursive: false,
            exclude: Vec::new(),
            dry_run: false,
            jobs: 4,
            on_action: None,
            delete: false,
            replace_directories: false,
            verify: false,
        }
    }
}

/// 同步计划的结果明细选项。
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct SyncPlanOptions {
    /// 在执行结果中记录文件路径明细。[`SyncPlan::preview_report`] 总是提供明细。
    pub track_paths: bool,
}

impl SyncPlanOptions {
    /// 在结果中记录文件路径明细。
    #[must_use]
    pub fn with_path_details(mut self, track: bool) -> Self {
        self.track_paths = track;
        self
    }
}

/// 已校验的本地到云端或云端到本地同步参数。
pub struct SyncRequest {
    source: SyncEndpoint,
    destination: SyncEndpoint,
    direction: SyncDirection,
    recursive: bool,
    exclude: Vec<Pattern>,
    execution: SyncExecuteOptions,
    dry_run: bool,
    delete: bool,
    replace_directories: bool,
    verify: bool,
}

/// 同步扫描结果和据此生成的操作计划。
#[must_use = "请查看计划或调用 execute 执行同步"]
pub struct SyncPlan {
    client: HttpClientWrapper,
    config: PersonalConfig<Config>,
    diff: SyncDiff,
    cloud: CloudSyncScan,
    local: Option<LocalSyncScan>,
    execution: SyncExecuteOptions,
    dry_run: bool,
    verify: bool,
    track_paths: bool,
    progress: Option<SharedProgressFactory>,
}

/// 同步生成的摘要或文件变更明细。
#[must_use = "请检查同步是否存在部分失败"]
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum SyncOutcome {
    /// 普通同步的汇总计数。
    Summary(SyncSummary),
    /// 校验同步或启用路径跟踪时返回的详细报告。
    Report(SyncReport),
}

impl SyncRequest {
    /// 校验同步端点和选项。源和目标必须分别位于本地和云端。
    pub fn new(
        source: SyncEndpoint,
        destination: SyncEndpoint,
        options: SyncOptions,
    ) -> Result<Self, ClientError> {
        let direction = sync_direction(&source, &destination)?;
        if options.replace_directories
            && (!options.recursive || direction != SyncDirection::LocalToCloud)
        {
            return Err(crate::error::invalid("仅递归上传支持替换同名云端目录"));
        }
        if options.verify {
            if direction != SyncDirection::LocalToCloud {
                return Err(ClientError::new(
                    crate::ClientErrorDetail::VerifyRequiresUpload,
                ));
            }
            if options.jobs != 1 {
                return Err(ClientError::new(
                    crate::ClientErrorDetail::VerifyRequiresSerial,
                ));
            }
        } else if !(1..=MAX_JOBS).contains(&options.jobs) {
            return Err(ClientError::new(
                crate::ClientErrorDetail::InvalidSyncJobs { max: MAX_JOBS },
            ));
        }
        Ok(Self {
            source: normalize_sync_endpoint(source)?,
            destination: normalize_sync_endpoint(destination)?,
            direction,
            recursive: options.recursive,
            exclude: compile_exclude_patterns(&options.exclude)
                .map_err(ClientError::from_anyhow)?,
            dry_run: options.dry_run,
            execution: SyncExecuteOptions {
                jobs: options.jobs,
                on_action: options.on_action,
            },
            delete: options.delete,
            replace_directories: options.replace_directories,
            verify: options.verify,
        })
    }

    pub(crate) async fn plan(
        self,
        mut config: PersonalConfig<Config>,
        client: HttpClientWrapper,
        options: SyncPlanOptions,
        progress: Option<SharedProgressFactory>,
    ) -> Result<SyncPlan, ClientError> {
        let diff_options = |local_root, cloud_root| SyncDiffOptions {
            direction: self.direction,
            delete: self.delete,
            replace_directories: self.replace_directories,
            local_root,
            cloud_root,
        };
        let (diff, cloud, local) = match (self.source, self.destination) {
            (SyncEndpoint::Local(local_root), SyncEndpoint::Cloud(cloud_root)) => {
                let (patterns, local_root, source) = tokio::task::spawn_blocking(move || {
                    let result =
                        scan_local_source(local_root, self.recursive, &self.exclude, self.delete);
                    result.map(|(root, source)| (self.exclude, root, source))
                })
                .await
                .map_err(ClientError::background)??;
                if self.verify
                    && self.delete
                    && !source.iter().any(|entry| entry.kind == SyncEntryKind::File)
                {
                    return Err(ClientError::new(
                        crate::ClientErrorDetail::VerifyDeleteRequiresSourceFile,
                    ));
                }
                let cloud = scan_personal_cloud(
                    config.as_ref(),
                    &client,
                    &cloud_root,
                    self.recursive,
                    &patterns,
                    self.direction,
                )
                .await
                .map_err(ClientError::from_anyhow)?;
                crate::step!("正在计算同步差异...");
                let diff = cloud.compute_upload_diff(
                    &source,
                    diff_options(local_root, cloud.root.clone()),
                    self.verify,
                );
                (diff, cloud, None)
            }
            (SyncEndpoint::Cloud(cloud_root), SyncEndpoint::Local(local_root)) => {
                let cloud = scan_personal_cloud(
                    config.as_ref(),
                    &client,
                    &cloud_root,
                    self.recursive,
                    &self.exclude,
                    self.direction,
                )
                .await
                .map_err(ClientError::from_anyhow)?;
                let (diff, local, cloud) = tokio::task::spawn_blocking(move || {
                    let mut local = scan_local_target(&local_root, self.recursive, &self.exclude)?;
                    local.validate_destinations(&cloud.items, &local_root)?;
                    crate::step!("正在计算同步差异...");
                    let diff = cloud.compute_download_diff(
                        &local,
                        SyncDiffOptions {
                            direction: self.direction,
                            delete: self.delete,
                            replace_directories: self.replace_directories,
                            local_root,
                            cloud_root,
                        },
                    );
                    if !self.dry_run {
                        local.snapshot_downloads(&diff.actions)?;
                    }
                    Ok::<_, anyhow::Error>((diff, local, cloud))
                })
                .await
                .map_err(ClientError::background)?
                .map_err(ClientError::from_anyhow)?;
                (diff, cloud, Some(local))
            }
            _ => unreachable!("同步端点已经校验"),
        };
        config.set_cloud_host(cloud.host.clone());
        Ok(SyncPlan {
            client,
            config,
            diff,
            cloud,
            local,
            execution: self.execution,
            dry_run: self.dry_run,
            verify: self.verify,
            track_paths: options.track_paths,
            progress,
        })
    }
}

impl SyncPlan {
    /// 扫描生成的原始操作列表，包含可能因冲突而取消的删除操作。
    pub fn actions(&self) -> &[SyncAction] {
        &self.diff.actions
    }

    /// 执行时是否只返回预览结果。
    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    /// 是否需要校验文件内容。
    pub fn is_verify(&self) -> bool {
        self.verify
    }

    /// 是否存在会阻止清理目标端多余条目的冲突。
    pub fn has_conflicts(&self) -> bool {
        self.diff.has_conflicts
    }

    /// 计划上传或下载的文件数和总字节数。总量溢出时字节数为 None。
    /// 校验模式包含待校验文件，实际传输量可能更小。
    pub fn transfer_totals(&self) -> (usize, Option<u64>) {
        self.actions()
            .iter()
            .filter_map(SyncAction::size)
            .fold((0, Some(0u64)), |(count, bytes), size| {
                (count + 1, bytes.and_then(|n| n.checked_add(size)))
            })
    }

    /// 借用计划逐项预览，保留冲突并跳过因冲突而取消的删除操作。
    pub fn preview_actions(&self) -> impl Iterator<Item = &SyncAction> + Clone {
        let blocked = self.has_conflicts();
        self.actions()
            .iter()
            .filter(move |action| !blocked || !matches!(action, SyncAction::Delete { .. }))
    }

    /// 从扫描快照生成包含文件路径的预览报告，不访问文件或网络。
    /// 预览不消耗计划，之后仍可按原请求调用 [`Self::execute`]。
    pub fn preview_report(&self) -> SyncReport {
        self.build_preview_report(true)
    }

    fn report(&self, dry_run: bool, track_paths: bool) -> SyncReport {
        let mut report = SyncReport::new(dry_run, track_paths);
        report.objects = self.diff.source_files;
        report.skipped = self.diff.skipped_files;
        report
    }

    fn build_preview_report(&self, track_paths: bool) -> SyncReport {
        let started = Instant::now();
        let mut report = self.report(true, track_paths);
        for action in self.preview_actions() {
            match action {
                SyncAction::Conflict { rel_path, reason } => {
                    report.log_failure(rel_path, anyhow::anyhow!("{reason}"));
                }
                SyncAction::Delete {
                    target, rel_path, ..
                } => {
                    // 文件变更报告不列出空目录的清理操作。
                    let file = match target {
                        SyncTarget::Cloud => self.cloud.file(rel_path).is_some(),
                        SyncTarget::Local => self
                            .local
                            .as_ref()
                            .is_some_and(|scan| scan.contains_file(rel_path)),
                    };
                    if file {
                        report.record_deleted(rel_path);
                    }
                }
                _ => report.record_file_action(action, &self.cloud),
            }
        }
        report.seconds = started.elapsed().as_secs_f64();
        report
    }

    /// 按请求的执行选项运行计划，并使用计划绑定的进度工厂。
    /// 下载到新路径时禁止覆盖，更新已有文件前会复核计划记录的版本和摘要。
    /// 版本检查与重命名之间仍有竞争窗口，执行期间请避免并发编辑同一目标。
    pub async fn execute(mut self) -> Result<SyncOutcome, ClientError> {
        let progress = self.progress.take();
        let progress = progress.as_deref().map(|make| make as &ProgressFactory<'_>);
        self.execute_with_progress(progress).await
    }

    /// 运行计划，使用本次显式传入的进度工厂。
    pub async fn execute_with_progress(
        self,
        progress: Option<&ProgressFactory<'_>>,
    ) -> Result<SyncOutcome, ClientError> {
        if self.dry_run {
            return Ok(if self.verify || self.track_paths {
                SyncOutcome::Report(self.build_preview_report(self.track_paths))
            } else {
                SyncOutcome::Summary(summarize_actions(self.preview_actions()))
            });
        }

        let remote = SyncCloud::new(self.config.as_ref(), &self.client, &self.cloud);
        if self.verify {
            let report = execute_verified_sync(
                remote,
                self.actions(),
                self.report(false, self.track_paths),
                progress,
            )
            .await;
            return Ok(SyncOutcome::Report(report));
        }

        let started = Instant::now();
        let mut report = self.track_paths.then(|| self.report(false, true));
        let summary = execute_scanned_sync(
            remote,
            self.diff.actions,
            self.execution,
            self.local.as_ref(),
            report.as_mut(),
            progress,
        )
        .await
        .map_err(ClientError::from_anyhow)?;
        if let Some(mut report) = report {
            report.created_dirs = summary.created_dirs;
            report.seconds = started.elapsed().as_secs_f64();
            Ok(SyncOutcome::Report(report))
        } else {
            Ok(SyncOutcome::Summary(summary))
        }
    }
}

impl SyncOutcome {
    /// 所有操作是否都没有报告失败。
    pub fn is_success(&self) -> bool {
        self.failed() == 0
    }
    /// 借用普通同步摘要。
    pub fn as_summary(&self) -> Option<&SyncSummary> {
        if let Self::Summary(s) = self {
            Some(s)
        } else {
            None
        }
    }
    /// 借用校验或启用路径跟踪时生成的报告。
    pub fn as_report(&self) -> Option<&SyncReport> {
        if let Self::Report(r) = self {
            Some(r)
        } else {
            None
        }
    }

    /// 返回结果中记录的失败数。部分操作失败时仍可能返回同步结果。
    pub fn failed(&self) -> usize {
        match self {
            Self::Summary(summary) => summary.failed,
            Self::Report(report) => report.failures.len(),
        }
    }
}
