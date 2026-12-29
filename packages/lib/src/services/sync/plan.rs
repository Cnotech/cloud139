use super::diff::{SyncDiff, SyncDiffOptions};
use super::executor::{MAX_JOBS, SyncExecuteOptions, execute_scanned_sync};
use super::local::{LocalSyncScan, scan_local_source, scan_local_target};
use super::paths::{normalize_sync_endpoint, sync_direction};
use super::remote::SyncCloud;
use super::report::SyncOutcome;
use super::scan::{CloudSyncScan, scan_personal_cloud};
use super::verify::execute_verified_sync;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::sync_item::{
    SyncAction, SyncDirection, SyncEndpoint, SyncEntryKind, SyncTarget,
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

/// 同步扫描及执行选项。默认只处理当前层，并发 4，不删除、不校验、不模拟、不替换目录。
/// 普通上传跳过同路径同大小文件。下载时间比较、排除规则和校验限制见 [crate::sync]。
/// [SyncRequest::new] 检查方向、选项组合和模式。扫描时核实云端根目录和单文件限制。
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
    /// 文件距最后修改的最短秒数。0 仍检查占用及版本。
    pub stable_for: u32,
    /// 整次同步共用的额外等待秒数。
    pub wait: u32,
}

impl SyncOptions {
    /// 设置文件稳定期（秒），默认关闭。
    #[must_use]
    pub fn with_stable_for(mut self, seconds: u32) -> Self {
        self.stable_for = seconds;
        self
    }
    /// 设置等待文件就绪的共享预算（秒），默认 15。
    #[must_use]
    pub fn with_wait(mut self, seconds: u32) -> Self {
        self.wait = seconds;
        self
    }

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
            stable_for: 0,
            wait: 15,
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
    checks: super::readiness::Checks,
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
    checks: super::readiness::Checks,
    dry_run: bool,
    verify: bool,
    track_paths: bool,
    progress: Option<SharedProgressFactory>,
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
            checks: super::readiness::Checks::new(options.stable_for, options.wait),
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
        let mut checks = self.checks;
        let diff_options = |local_root, cloud_root| SyncDiffOptions {
            direction: self.direction,
            delete: self.delete,
            replace_directories: self.replace_directories,
            local_root,
            cloud_root,
        };
        let (diff, cloud, local) = match (self.source, self.destination) {
            (SyncEndpoint::Local(local_root), SyncEndpoint::Cloud(cloud_root)) => {
                let (patterns, local_root, source, scanned) =
                    tokio::task::spawn_blocking(move || {
                        let result = scan_local_source(
                            local_root,
                            self.recursive,
                            &self.exclude,
                            self.delete,
                            &mut checks,
                        );
                        result.map(|(root, source)| (self.exclude, root, source, checks))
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
                checks = scanned;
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
                    let local = scan_local_target(&local_root, self.recursive, &self.exclude)?;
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

                    Ok::<_, anyhow::Error>((diff, local, cloud))
                })
                .await
                .map_err(ClientError::background)?
                .map_err(ClientError::from_anyhow)?;
                (diff, cloud, Some(local))
            }
            _ => unreachable!("同步端点已经校验"),
        };
        let (diff, local, checks) = tokio::task::spawn_blocking(move || {
            let mut local = local;
            if let Some(scan) = &local {
                scan.register_downloads(&diff.actions, &mut checks);
            }
            for action in &diff.actions {
                checks.check(action, local.as_mut(), self.dry_run, false);
            }
            (diff, local, checks)
        })
        .await
        .map_err(ClientError::background)?;
        config.set_cloud_host(cloud.host.clone());
        Ok(SyncPlan {
            client,
            config,
            diff,
            cloud,
            local,
            execution: self.execution,
            checks,
            dry_run: self.dry_run,
            verify: self.verify,
            track_paths: options.track_paths,
            progress,
        })
    }
}

impl SyncPlan {
    /// 扫描生成的原始操作列表，包含可能因冲突而取消的删除操作。
    pub fn raw_actions(&self) -> &[SyncAction] {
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
        self.raw_actions()
            .iter()
            .filter_map(SyncAction::size)
            .fold((0, Some(0u64)), |(count, bytes), size| {
                (count + 1, bytes.and_then(|n| n.checked_add(size)))
            })
    }

    /// 预览时暂缓的路径与原因。暂缓不会触发清理。
    pub fn deferred(&self) -> impl Iterator<Item = &super::SyncFailure> + Clone {
        self.checks.faults.values()
    }

    /// 借用计划逐项预览，保留冲突并跳过因冲突而取消的删除操作。
    pub fn preview_actions(&self) -> impl Iterator<Item = &SyncAction> + Clone {
        let blocked = self.has_conflicts() || !self.checks.faults.is_empty();
        self.raw_actions().iter().filter(move |action| {
            (!blocked || !matches!(action, SyncAction::Delete { .. }))
                && !self.checks.faults.contains_key(action.relative_path())
        })
    }

    /// 即将随替换目录一起移入回收站的子路径。仅对计划中确实要替换的目录返回结果。
    pub fn replacement_descendants(&self) -> impl Iterator<Item = &str> + Clone {
        self.preview_actions()
            .filter_map(|action| match action {
                SyncAction::Upload {
                    rel_path,
                    replace_directory_id: Some(_),
                    ..
                } => Some(rel_path.as_str()),
                _ => None,
            })
            .flat_map(|path| {
                self.cloud
                    .descendant_file_paths(path)
                    .chain(self.cloud.descendant_directories(path))
            })
    }

    /// 从扫描快照生成包含文件路径的预览报告，不访问文件或网络。
    /// 预览不消耗计划，之后仍可按原请求调用 [`Self::execute`]。
    pub fn preview_report(&self) -> SyncOutcome {
        self.build_preview_report(true)
    }

    fn report(&self, dry_run: bool, track_paths: bool) -> SyncOutcome {
        let mut report = SyncOutcome::new(dry_run, track_paths);
        report.objects = self.diff.source_files;
        report.skipped = self.diff.skipped_files;
        report.verify = self.verify;
        let skips = self
            .raw_actions()
            .iter()
            .filter(|a| matches!(a, SyncAction::Skip { .. }))
            .count();
        report.unexecuted = self.raw_actions().len() - skips;
        report.skipped_other = skips - report.skipped;
        report
    }

    fn build_preview_report(&self, track_paths: bool) -> SyncOutcome {
        let started = Instant::now();
        let mut report = self.report(true, track_paths);
        report.failures.extend(self.deferred().cloned());
        self.remove_deferred_counts(&mut report);
        for action in self.preview_actions() {
            if !matches!(action, SyncAction::Skip { .. }) {
                report.unexecuted -= 1;
            }
            match action {
                SyncAction::Conflict { rel_path, reason } => {
                    report.record_conflict(rel_path, reason);
                }
                SyncAction::Delete {
                    target, rel_path, ..
                } => {
                    let file = match target {
                        SyncTarget::Cloud => self.cloud.file(rel_path).is_some(),
                        SyncTarget::Local => self
                            .local
                            .as_ref()
                            .is_some_and(|scan| scan.contains_file(rel_path)),
                    };
                    report.record_delete(rel_path, file);
                }
                _ => report.record_action(action, &self.cloud),
            }
        }
        report.seconds = started.elapsed().as_secs_f64();
        report
    }

    fn remove_deferred_counts(&self, report: &mut SyncOutcome) {
        for action in self
            .raw_actions()
            .iter()
            .filter(|a| self.checks.faults.contains_key(a.relative_path()))
        {
            if matches!(action, SyncAction::Skip { .. }) {
                report.skipped = report.skipped.saturating_sub(1);
            } else {
                report.unexecuted -= 1;
            }
        }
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
        mut self,
        progress: Option<&ProgressFactory<'_>>,
    ) -> Result<SyncOutcome, ClientError> {
        if self.dry_run {
            return Ok(self.build_preview_report(self.track_paths));
        }
        let started = Instant::now();
        let mut report = self.report(false, self.track_paths);
        let evidence = self.checks.clone();
        let remote = SyncCloud::new(self.config.as_ref(), &self.client, &self.cloud, &evidence);
        let mut retained = std::collections::BTreeMap::new();
        let mut pending = Vec::new();
        let mut ready = Vec::new();
        let mut deletes = Vec::new();
        for action in &self.diff.actions {
            if matches!(action, SyncAction::Delete { .. }) {
                deletes.push(action);
            } else if self.checks.check(action, self.local.as_mut(), false, false) {
                ready.push(action);
            } else if self.checks.retryable(action.relative_path()) {
                pending.push(action);
            }
        }
        // 同一轮所有文件共用一个截止时间，等待期间不占传输窗口。
        let mut deadline = None;
        let mut cleanup = false;
        loop {
            if self.verify {
                execute_verified_sync(&remote, &ready, &mut retained, &mut report, progress).await;
            } else {
                execute_scanned_sync(
                    &remote,
                    &ready,
                    &self.execution,
                    self.local.as_ref(),
                    &mut report,
                    progress,
                )
                .await;
            }
            if cleanup || self.client.execution.stopped() {
                break;
            }
            ready.clear();
            if !pending.is_empty() && self.checks.wait > 0 {
                use tokio::time::{Duration, Instant as Clock};
                let end = *deadline.get_or_insert_with(|| {
                    Clock::now() + Duration::from_secs(self.checks.wait.into())
                });
                if Clock::now() < end {
                    if !pending
                        .iter()
                        .any(|a| self.checks.faults[a.relative_path()].retries == 0)
                    {
                        tokio::time::sleep_until(
                            end.min(Clock::now() + Duration::from_millis(500)),
                        )
                        .await;
                    }
                    pending.retain(|&action| {
                        if self.checks.check(action, self.local.as_mut(), false, true) {
                            ready.push(action);
                            false
                        } else {
                            self.checks.retryable(action.relative_path())
                        }
                    });
                    continue;
                }
            }
            if !report.failures.is_empty() || !self.checks.faults.is_empty() || deletes.is_empty() {
                break;
            }
            // 已处理的源在等待其他文件时也可能发生改变，清理前统一复核。
            for action in &self.diff.actions {
                if matches!(action, SyncAction::Upload { .. } | SyncAction::Skip { .. })
                    && let Err(e) = self.checks.confirm(action.relative_path())
                {
                    report.log_failure(action.relative_path(), e.into());
                }
            }
            if !report.failures.is_empty() {
                break;
            }
            ready = std::mem::take(&mut deletes);
            cleanup = true;
        }
        self.remove_deferred_counts(&mut report);
        for failure in self.checks.faults.into_values() {
            crate::error!(
                "同步未完成: {} · {} · 重试 {} 次",
                failure.path,
                failure.error,
                failure.retries
            );
            report.failures.push(failure);
        }
        report.seconds = started.elapsed().as_secs_f64();
        Ok(report)
    }
}
