use super::local::LocalSyncScan;
use super::publish::{SyncUploadPlan, upload_sync_to_parent};
use super::remote::{SYNC_BACKOFF_SECS, SYNC_RETRIES, SyncCloud};
use super::report::SyncReport;
use super::scan::CloudSyncScan;
use crate::models::sync_item::{SyncAction, SyncSummary, SyncTarget};
use crate::progress::{Progress, ProgressFactory, complete_progress};
use crate::services::download::transfer::{ScannedDownload, download_scanned_personal};
use crate::utils::path::check_local_path;
use crate::utils::remote_path;
use anyhow::{Context, Result, ensure};
use futures_util::StreamExt;
use std::path::Path;

/// 单次同步允许的最大传输并发数。
pub const MAX_JOBS: usize = 32;

/// 控制同步计划如何执行。
#[derive(Debug, Clone)]
pub(crate) struct SyncExecuteOptions {
    /// 传输并发数，范围为 `1..=MAX_JOBS`。
    pub jobs: usize,
    /// 在操作成功时通知调用方。
    pub on_action: Option<super::plan::ActionCallback>,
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
    let execution = &remote.client.execution;
    let jobs = if execution.managed() { 1 } else { options.jobs };
    let mut summary = SyncSummary {
        skipped: count_skips(&actions),
        ..SyncSummary::default()
    };
    let run = |action| {
        let remote = &remote;
        async move {
            let bar = make_action_progress(progress, action);
            let mut file_changed = false;
            let outcome =
                execute_one_action(action, bar.clone(), remote, local, &mut file_changed).await;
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
        if execution.stopped() {
            break;
        }
        record_result(
            &mut summary,
            report.as_deref_mut(),
            run(action).await,
            &options,
            cloud,
        );
    }
    // 只创建并发窗口内的任务，避免把借用动作的映射闭包保留在异步流中。
    let mut pending = futures_util::stream::FuturesUnordered::new();
    let mut transfers = transfers.into_iter();
    loop {
        while pending.len() < jobs && !execution.stopped() {
            let Some(action) = transfers.next() else {
                break;
            };
            pending.push(run(action));
        }
        let Some(result) = pending.next().await else {
            break;
        };
        record_result(&mut summary, report.as_deref_mut(), result, &options, cloud);
    }
    if summary.failed == 0 {
        for action in deletes {
            record_result(
                &mut summary,
                report.as_deref_mut(),
                run(action).await,
                &options,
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
    options: &SyncExecuteOptions,
    cloud: &CloudSyncScan,
) {
    if file_changed && let Some(report) = report.as_deref_mut() {
        report.record_file_action(action, cloud);
    }
    if let Err(error) = outcome {
        let path = action.relative_path();
        let detail = format!("{error:#}");
        let message = format!("同步失败: {path}: {detail}");
        crate::error!("{message}");
        if let Some(report) = report {
            report.record_failure(path, &error, detail);
        }
        summary.failed += 1;
        return;
    }
    if let Some(callback) = &options.on_action {
        (callback.0)(action);
    }
    merge_summary(summary, summary_for_success(action));
}

fn count_skips(actions: &[SyncAction]) -> usize {
    actions
        .iter()
        .filter(|a| matches!(a, SyncAction::Skip { .. }))
        .count()
}

pub(crate) fn summarize_actions<'a>(actions: impl Iterator<Item = &'a SyncAction>) -> SyncSummary {
    let mut summary = SyncSummary::default();
    for action in actions {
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
    progress?(action.relative_path(), length)
}

async fn execute_one_action(
    action: &SyncAction,
    pb: Option<Progress>,
    remote: &SyncCloud<'_>,
    local: Option<&LocalSyncScan>,
    file_changed: &mut bool,
) -> Result<()> {
    let cloud = remote.scan;
    match action {
        SyncAction::Upload {
            local_abs,
            rel_path,
            remote_abs,
            replace_directory_id,
            ..
        } => {
            // 创建缺失的云端父目录前，先校验本地源文件。
            crate::services::upload::upload_size(local_abs).await?;
            let remote_dir = remote_path::parent(remote_abs);
            let file_name = local_abs
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "无法读取本地文件名: {}",
                        crate::display_native_path(local_abs)
                    )
                })?;
            let parent_id = remote.ensure_directory(remote_dir).await?;
            upload_sync_to_parent(
                remote.config,
                remote.client,
                local_abs,
                SyncUploadPlan {
                    scan: cloud,
                    rel_path,
                    parent_id: &parent_id,
                    remote_parent: remote_dir,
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
            local_abs,
            cloud_mtime,
            ..
        } => {
            check_local_path(local_abs).await?;
            ensure!(
                !tokio::fs::metadata(local_abs)
                    .await
                    .is_ok_and(|m| m.is_dir()),
                "本地同名目录阻止下载: {}",
                crate::display_native_path(local_abs)
            );
            let execution = &remote.client.execution;
            if execution.managed() {
                execution
                    .create_dirs(crate::utils::path::local_parent_directory(local_abs))
                    .await?;
            }
            // 下载是读操作，断连就地重试；每次重试从头写本地文件（download 内部重建）。
            let file = cloud.file(rel_path).context("扫描缺少云端文件")?;
            let id = file.id.as_deref().context("云端文件缺少有效的扫描 ID")?;
            let download = ScannedDownload {
                file_id: id,
                path: local_abs,
                size: file.size,
                mtime: *cloud_mtime,
                conflict: local
                    .context("下载需要本地扫描记录")?
                    .download_conflict(rel_path),
            };
            crate::utils::retry::with_retries(SYNC_RETRIES, SYNC_BACKOFF_SECS, || async {
                if execution.stopped() {
                    return Err(crate::ClientError::new(
                        crate::ClientErrorDetail::OperationCancelled,
                    )
                    .into());
                }
                download_scanned_personal(
                    remote.config,
                    remote.client,
                    &cloud.host,
                    &download,
                    pb.clone(),
                )
                .await
                .map_err(Into::into)
            })
            .await?;
            *file_changed = true;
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
                    .confirm(rel_path, path)
                    .await?;
                use crate::execution::{Event, Receipt, Step};
                let execution = &remote.client.execution;
                if execution.managed() {
                    execution.emit(Event::Intent(Step::RemoveLocal {
                        path: path.into(),
                        directory: metadata.is_dir(),
                    }))?;
                    local
                        .context("删除本地条目需要扫描记录")?
                        .confirm(rel_path, path)
                        .await?;
                }
                if metadata.is_file() {
                    tokio::fs::remove_file(path).await?;
                    *file_changed = true;
                } else {
                    tokio::fs::remove_dir(path).await?;
                }
                execution.emit(Event::Receipt(Receipt::Done))?;
            }
            SyncTarget::Cloud => {
                remote.delete_extra(rel_path).await?;
                *file_changed = cloud.file(rel_path).is_some();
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
                check_local_path(path).await?;
                remote.client.execution.create_dirs(path).await?;
            }
        },
        SyncAction::Conflict { reason, .. } => anyhow::bail!("{reason}"),
        SyncAction::Skip { .. } => {}
    }

    Ok(())
}
