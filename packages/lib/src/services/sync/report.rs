use super::scan::CloudSyncScan;
use crate::error::ClientError;
use crate::models::sync_item::{ChangeKind, FileEntry, SyncAction, SyncEntryKind};
use crate::utils::retry::RetryError;
use serde::Serialize;
use std::collections::HashSet;

/// 同步的计数、耗时、失败信息和可选的文件路径明细。
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub objects: usize,
    pub uploaded: usize,
    pub downloaded: usize,
    pub skipped: usize,
    pub deleted: usize,
    pub hash_missing: usize,
    pub seconds: f64,
    pub failures: Vec<SyncFailure>,
    pub dry_run: bool,
    /// 已确认的文件变更。
    pub changes: Vec<SyncFileChange>,
    /// 预览时记录的文件操作。
    pub plan: Vec<SyncFileChange>,
    #[serde(skip)]
    track_paths: bool,
}

#[derive(Serialize)]
pub struct SyncFailure {
    pub path: String,
    pub error: String,
    pub retries: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileOperation {
    Upload,
    Download,
    Delete,
    Verify,
}

#[derive(Serialize)]
pub struct SyncFileChange {
    pub path: String,
    pub action: FileOperation,
}

impl SyncReport {
    pub(super) fn new(dry_run: bool, track_paths: bool) -> Self {
        Self {
            dry_run,
            track_paths,
            ..Self::default()
        }
    }

    pub(super) fn count_source_files(&mut self, source: &[FileEntry], actions: &[SyncAction]) {
        let skipped: HashSet<_> = actions
            .iter()
            .filter_map(|action| match action {
                SyncAction::Skip { rel_path } => Some(rel_path.as_str()),
                _ => None,
            })
            .collect();
        for entry in source
            .iter()
            .filter(|entry| entry.kind == SyncEntryKind::File)
        {
            self.objects += 1;
            self.skipped += usize::from(skipped.contains(entry.rel_path.as_str()));
        }
    }

    pub(super) fn record_file_action(
        &mut self,
        action: &SyncAction,
        cloud: Option<&CloudSyncScan>,
    ) {
        match action {
            SyncAction::Upload {
                rel_path,
                change: ChangeKind::Verify,
                ..
            } if self.dry_run => self.record(FileOperation::Verify, rel_path),
            SyncAction::Upload {
                rel_path,
                replace_directory_id,
                ..
            } => {
                self.record(FileOperation::Upload, rel_path);
                if self.track_paths
                    && replace_directory_id.is_some()
                    && let Some(cloud) = cloud
                {
                    for path in cloud.descendant_file_paths(rel_path) {
                        self.record_deleted(path);
                    }
                }
            }
            SyncAction::Download { rel_path, .. } => self.record(FileOperation::Download, rel_path),
            SyncAction::Delete { rel_path, .. } => self.record_deleted(rel_path),
            _ => {}
        }
    }

    pub(super) fn record_deleted(&mut self, path: &str) {
        self.record(FileOperation::Delete, path);
    }

    fn record(&mut self, action: FileOperation, path: &str) {
        match action {
            FileOperation::Upload => self.uploaded += 1,
            FileOperation::Download => self.downloaded += 1,
            FileOperation::Delete => self.deleted += 1,
            FileOperation::Verify => {}
        }
        if self.track_paths {
            let entries = if self.dry_run {
                &mut self.plan
            } else {
                &mut self.changes
            };
            entries.push(SyncFileChange {
                path: path.into(),
                action,
            });
        }
    }

    pub(super) fn record_failure(&mut self, path: &str, error: &anyhow::Error, message: String) {
        let retries = error
            .downcast_ref::<RetryError>()
            .map(|error| error.attempts)
            .or_else(|| {
                error
                    .downcast_ref::<ClientError>()
                    .and_then(|error| match error {
                        ClientError::Retried { attempts, .. } => Some(*attempts),
                        _ => None,
                    })
            })
            .unwrap_or(0);
        self.failures.push(SyncFailure {
            path: path.into(),
            error: message,
            retries,
        });
    }

    pub(super) fn log_failure(&mut self, path: &str, error: anyhow::Error) {
        let message = format!("{error:#}");
        crate::error!("同步失败: {path}: {message}");
        self.record_failure(path, &error, message);
    }

    pub fn sort_paths(&mut self) {
        for entries in [&mut self.changes, &mut self.plan] {
            entries.sort_unstable_by(|left, right| {
                left.path
                    .cmp(&right.path)
                    .then(left.action.cmp(&right.action))
            });
        }
        self.failures
            .sort_by(|left, right| left.path.cmp(&right.path));
    }
}

/// 将同步操作格式化为一行文本。预览时附加标记。
pub fn format_action_line(action: &SyncAction, dry_run: bool) -> String {
    let prefix = if dry_run { "(DRY RUN) " } else { "" };
    match action {
        SyncAction::Upload {
            rel_path, change, ..
        }
        | SyncAction::Download {
            rel_path, change, ..
        } => {
            format!("{}{} {}", prefix, change_marker(*change), rel_path)
        }
        SyncAction::CreateDir { rel_path, .. } => format!("{}cd+++++++++ {}", prefix, rel_path),
        SyncAction::Delete { rel_path, .. } => format!("{}*deleting   {}", prefix, rel_path),
        SyncAction::Skip { rel_path } => format!("{}skipping    {}", prefix, rel_path),
        SyncAction::Conflict { rel_path, reason } => {
            format!("{prefix}*conflict    {rel_path}：{reason}")
        }
    }
}

fn change_marker(change: ChangeKind) -> &'static str {
    match change {
        ChangeKind::New => ">f+++++++++",
        ChangeKind::SizeOrTime => ">f.st......",
        ChangeKind::Verify => "?f.sha256..",
    }
}

#[cfg(test)]
mod tests {
    use super::SyncReport;
    use crate::error::ClientError;

    /// 同步失败里的 retries 要能读出上传步骤的实际重试次数。
    #[test]
    fn failure_retries_come_from_client_retry_count() {
        let mut report = SyncReport::default();
        let error = anyhow::Error::new(ClientError::Retried {
            attempts: 2,
            source: Box::new(ClientError::Api("完成上传失败".into())),
        })
        .context("同步上传 pack.bin 失败");
        report.record_failure("pack.bin", &error, format!("{error:#}"));
        assert_eq!(report.failures[0].retries, 2);
    }
}
