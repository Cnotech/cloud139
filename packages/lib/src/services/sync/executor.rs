use super::publish::{SyncUploadPlan, upload_sync_to_parent};
use super::remote::{SYNC_BACKOFF_SECS, SYNC_RETRIES, SyncCloud};
use super::report::{SyncReport, format_action_line};
use super::scan::CloudSyncScan;
#[cfg(test)]
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::models::sync_item::{SyncAction, SyncSummary, SyncTarget};
use crate::progress::{Progress, ProgressFactory, complete_progress};
use crate::services::local_scan::LocalSyncScan;
use crate::utils::path::safe_local;
use anyhow::{Context, Result, ensure};
use futures_util::StreamExt;
use std::path::Path;

/// 单次同步允许的最大传输并发数。
pub const MAX_JOBS: usize = 32;

/// 控制同步计划如何执行。
#[derive(Debug, Clone, Copy)]
pub(crate) struct SyncExecuteOptions {
    /// 仅预览计划，跳过写入、传输和删除操作。
    pub dry_run: bool,
    /// 传输并发数，范围为 `1..=MAX_JOBS`。
    pub jobs: usize,
    /// 执行时通过库的日志输出逐条操作信息。
    pub print_actions: bool,
}

impl SyncExecuteOptions {
    #[cfg(test)]
    pub(super) fn validate_jobs_for_test(&self) -> Result<()> {
        ensure!(
            (1..=MAX_JOBS).contains(&self.jobs),
            "同步并发数量必须介于 1 和 {MAX_JOBS} 之间"
        );
        Ok(())
    }
}

/// 直接执行测试提供的同步操作，跳过扫描。
#[cfg(test)]
pub(crate) async fn execute_sync_actions_for_test(
    config: &Config,
    actions: Vec<SyncAction>,
    options: SyncExecuteOptions,
) -> Result<SyncSummary> {
    let config = PersonalConfig::new(config)?;
    options.validate_jobs_for_test()?;
    let client = HttpClientWrapper::new()?;
    let remote = SyncCloud::new(config, &client, None);
    execute_scanned_sync(remote, actions, options, None, None, None).await
}

pub(super) async fn execute_scanned_sync(
    remote: SyncCloud<'_>,
    actions: Vec<SyncAction>,
    options: SyncExecuteOptions,
    local: Option<&LocalSyncScan>,
    mut report: Option<&mut SyncReport>,
    progress: Option<&ProgressFactory<'_>>,
) -> Result<SyncSummary> {
    let cloud = remote.scan;
    if options.dry_run {
        if let Some(report) = report {
            record_plan(report, &actions, cloud, local);
        }
        return Ok(summarize_actions(&actions));
    }

    let mut summary = SyncSummary {
        skipped: count_skips(&actions),
        ..SyncSummary::default()
    };
    let run = |action| {
        let remote = &remote;
        async move {
            let bar = make_action_progress(progress, action);
            let mut file_changed = false;
            let outcome = execute_one_action(
                remote.config,
                action,
                bar.clone(),
                remote,
                cloud,
                local,
                &mut file_changed,
            )
            .await;
            complete_progress(bar.as_ref(), outcome.is_ok());
            (action, file_changed, outcome)
        }
    };

    // 开始传输前先创建父目录。删除操作最后执行，
    // 先删除子条目，再删除父目录。
    let (directories, remaining): (Vec<_>, Vec<_>) = actions
        .iter()
        .filter(|action| !matches!(action, SyncAction::Skip { .. }))
        .partition(|action| matches!(action, SyncAction::CreateDir { .. }));
    let (deletes, transfers): (Vec<_>, Vec<_>) = remaining
        .into_iter()
        .partition(|action| matches!(action, SyncAction::Delete { .. }));
    for action in directories {
        record_result(
            &mut summary,
            report.as_deref_mut(),
            run(action).await,
            options,
            cloud,
        );
    }
    let mut pending =
        futures_util::stream::iter(transfers.into_iter().map(run)).buffer_unordered(options.jobs);
    while let Some(result) = pending.next().await {
        record_result(&mut summary, report.as_deref_mut(), result, options, cloud);
    }
    if summary.failed == 0 {
        for action in deletes {
            record_result(
                &mut summary,
                report.as_deref_mut(),
                run(action).await,
                options,
                cloud,
            );
            if summary.failed > 0 {
                break;
            }
        }
    }
    Ok(summary)
}

fn record_result(
    summary: &mut SyncSummary,
    mut report: Option<&mut SyncReport>,
    (action, file_changed, outcome): (&SyncAction, bool, Result<()>),
    options: SyncExecuteOptions,
    cloud: Option<&CloudSyncScan>,
) {
    if file_changed && let Some(report) = report.as_deref_mut() {
        report.record_file_action(action, cloud);
    }
    if let Err(error) = outcome {
        let path = action_rel_path(action);
        let detail = format!("{error:#}");
        let message = format!("同步失败: {path}: {detail}");
        crate::error!("{message}");
        if let Some(report) = report {
            report.record_failure(path, &error, detail);
        }
        summary.failed += 1;
        return;
    }
    if options.print_actions {
        let message = format_action_line(action, false);
        crate::step!("{message}");
    }
    merge_summary(summary, summary_for_success(action));
}

fn record_plan(
    report: &mut SyncReport,
    actions: &[SyncAction],
    cloud: Option<&CloudSyncScan>,
    local: Option<&LocalSyncScan>,
) {
    let can_delete = !actions
        .iter()
        .any(|action| matches!(action, SyncAction::Conflict { .. }));
    for action in actions {
        match action {
            SyncAction::Conflict { rel_path, reason } => {
                report.record_failure(rel_path, &anyhow::anyhow!("{reason}"), (*reason).into());
            }
            SyncAction::Delete {
                rel_path, target, ..
            } => {
                let file = match target {
                    SyncTarget::Cloud => cloud.is_some_and(|scan| scan.file(rel_path).is_some()),
                    SyncTarget::Local => local.is_some_and(|scan| scan.contains_file(rel_path)),
                };
                if can_delete && file {
                    report.record_deleted(rel_path);
                }
            }
            _ => report.record_file_action(action, cloud),
        }
    }
}

fn count_skips(actions: &[SyncAction]) -> usize {
    actions
        .iter()
        .filter(|a| matches!(a, SyncAction::Skip { .. }))
        .count()
}

fn summarize_actions(actions: &[SyncAction]) -> SyncSummary {
    let mut summary = SyncSummary {
        skipped: count_skips(actions),
        ..SyncSummary::default()
    };
    for action in actions
        .iter()
        .filter(|a| !matches!(a, SyncAction::Skip { .. }))
    {
        merge_summary(&mut summary, summary_for_success(action));
    }
    summary
}

fn summary_for_success(action: &SyncAction) -> SyncSummary {
    match action {
        SyncAction::Upload { size, .. } | SyncAction::Download { size, .. } => SyncSummary {
            transferred: 1,
            bytes: *size,
            ..SyncSummary::default()
        },
        SyncAction::CreateDir { .. } => SyncSummary {
            created_dirs: 1,
            ..SyncSummary::default()
        },
        SyncAction::Delete { .. } => SyncSummary {
            deleted: 1,
            ..SyncSummary::default()
        },
        SyncAction::Skip { .. } => SyncSummary {
            skipped: 1,
            ..SyncSummary::default()
        },
        SyncAction::Conflict { .. } => SyncSummary {
            failed: 1,
            ..SyncSummary::default()
        },
    }
}

fn merge_summary(total: &mut SyncSummary, next: SyncSummary) {
    total.transferred += next.transferred;
    total.skipped += next.skipped;
    total.deleted += next.deleted;
    total.created_dirs += next.created_dirs;
    total.failed += next.failed;
    total.bytes += next.bytes;
}

fn make_action_progress(
    progress: Option<&ProgressFactory<'_>>,
    action: &SyncAction,
) -> Option<Progress> {
    let length = match action {
        SyncAction::Upload { size, .. } | SyncAction::Download { size, .. } => *size,
        _ => return None,
    };
    progress?(action_rel_path(action), length)
}

fn action_rel_path(action: &SyncAction) -> &str {
    match action {
        SyncAction::Upload { rel_path, .. }
        | SyncAction::Download { rel_path, .. }
        | SyncAction::CreateDir { rel_path, .. }
        | SyncAction::Delete { rel_path, .. }
        | SyncAction::Conflict { rel_path, .. }
        | SyncAction::Skip { rel_path } => rel_path,
    }
}

async fn execute_one_action(
    config: PersonalConfig<&Config>,
    action: &SyncAction,
    pb: Option<Progress>,
    remote: &SyncCloud<'_>,
    cloud: Option<&CloudSyncScan>,
    local: Option<&LocalSyncScan>,
    file_changed: &mut bool,
) -> Result<()> {
    match action {
        SyncAction::Upload {
            local_abs,
            rel_path,
            remote_abs,
            replace_directory_id,
            ..
        } => {
            // 创建缺失的云端父目录前，先校验本地源文件。
            crate::services::upload::checked_upload_size(local_abs)?;
            let remote_dir = remote_parent(remote_abs);
            let file_name = local_abs
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| anyhow::anyhow!("无法读取本地文件名: {}", local_abs.display()))?;
            let parent_id = remote.ensure_directory(&remote_dir).await?;
            let listing = remote.listing().await?;
            upload_sync_to_parent(
                config,
                remote.client,
                local_abs,
                SyncUploadPlan {
                    host: listing.host(),
                    scan: cloud,
                    rel_path,
                    parent_id: &parent_id,
                    remote_parent: &remote_dir,
                    file_name,
                    replace_directory_id: replace_directory_id.as_deref(),
                    hash_missing: None,
                    file_changed,
                },
                pb,
            )
            .await?;
        }
        SyncAction::Download {
            rel_path,
            remote_abs,
            local_abs,
            cloud_mtime,
            ..
        } => {
            safe_local(local_abs)?;
            ensure!(
                !local_abs.is_dir(),
                "本地同名目录阻止下载: {}",
                local_abs.display()
            );
            // 下载是读操作，断连就地重试；每次重试从头写本地文件（download 内部重建）。
            let scanned = cloud
                .map(|scan| {
                    let file = scan.file(rel_path).context("扫描缺少云端文件")?;
                    let id = file.id.as_deref().context("云端文件缺少有效的扫描 ID")?;
                    Ok::<_, anyhow::Error>((scan.host.as_str(), id, file.size))
                })
                .transpose()?;
            crate::utils::retry::with_retries(SYNC_RETRIES, SYNC_BACKOFF_SECS, || {
                let attempt_pb = pb.clone();
                async move {
                    if let Some((host, id, size)) = scanned {
                        crate::services::download::download_scanned_personal(
                            config,
                            remote.client,
                            host,
                            id,
                            local_abs,
                            attempt_pb,
                            size,
                        )
                        .await?;
                        Ok(())
                    } else {
                        crate::services::download::download_remote_path(
                            config,
                            remote.client,
                            remote_abs,
                            local_abs,
                            attempt_pb,
                            false,
                        )
                        .await
                        .map_err(Into::into)
                    }
                }
            })
            .await?;
            *file_changed = true;
            if let Some(mtime) = cloud_mtime {
                let file_time = filetime::FileTime::from_unix_time(*mtime, 0);
                filetime::set_file_mtime(local_abs, file_time)?;
            }
        }
        SyncAction::Delete {
            rel_path,
            target,
            target_abs,
        } => match target {
            SyncTarget::Local => {
                let path = Path::new(target_abs);
                let metadata = local
                    .context("删除本地条目需要扫描记录")?
                    .confirm(rel_path, path)?;
                if metadata.is_file() {
                    tokio::fs::remove_file(path).await?;
                    *file_changed = true;
                } else {
                    tokio::fs::remove_dir(path).await?;
                }
            }
            SyncTarget::Cloud => {
                remote.delete_extra(rel_path).await?;
                *file_changed = cloud.is_some_and(|scan| scan.file(rel_path).is_some());
            }
        },
        SyncAction::CreateDir {
            target, target_abs, ..
        } => match target {
            SyncTarget::Cloud => {
                remote.ensure_directory(target_abs).await?;
            }
            SyncTarget::Local => {
                let path = Path::new(target_abs);
                safe_local(path)?;
                tokio::fs::create_dir_all(path).await?;
            }
        },
        SyncAction::Conflict { reason, .. } => anyhow::bail!("{reason}"),
        SyncAction::Skip { .. } => {}
    }

    Ok(())
}

fn remote_parent(remote_abs: &str) -> String {
    let trimmed = remote_abs.trim_end_matches('/');
    match trimmed.rsplit_once('/') {
        Some(("", _)) | None => "/".to_string(),
        Some((parent, _)) => parent.to_string(),
    }
}
