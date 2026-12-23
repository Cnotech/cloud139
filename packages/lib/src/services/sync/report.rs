use super::scan::CloudSyncScan;
use crate::error::ClientError;
use crate::models::sync_item::{ChangeKind, FileEntry, SyncAction, SyncEntryKind};
use crate::utils::retry::RetryError;
use serde::Serialize;
use std::collections::HashSet;

/// 同步的计数、耗时、失败信息和可选的文件路径明细。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    /// 源文件总数。
    pub objects: usize,
    /// 上传文件数。
    pub uploaded: usize,
    /// 下载文件数。
    pub downloaded: usize,
    /// 跳过的文件数。
    pub skipped: usize,
    /// 执行时成功完成的建目录操作数。文件变更报告的序列化格式不包含此项。
    #[serde(skip)]
    pub created_dirs: usize,
    /// 删除的条目数。
    pub deleted: usize,
    /// 缺少可比较哈希的文件数。
    pub hash_missing: usize,
    /// 同步耗时，单位为秒。
    pub seconds: f64,
    /// 失败明细。
    pub failures: Vec<SyncFailure>,
    /// 是否仅预览。
    pub dry_run: bool,
    /// 已确认的文件变更。
    pub changes: Vec<SyncFileChange>,
    /// 预览时记录的文件操作。
    pub plan: Vec<SyncFileChange>,
    #[serde(skip)]
    track_paths: bool,
}

/// 单个路径的同步失败记录。
#[non_exhaustive]
#[derive(Debug, Clone, Serialize)]
pub struct SyncFailure {
    /// 相对于同步根目录的路径。
    pub path: String,
    /// 失败原因。
    pub error: String,
    /// 已发生的重试次数。
    pub retries: u32,
}

/// 报告中记录的文件操作类型。
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileOperation {
    /// 上传文件。
    Upload,
    /// 下载文件。
    Download,
    /// 删除条目。
    Delete,
    /// 校验内容。
    Verify,
}

/// 单个文件的变更或计划。
#[non_exhaustive]
#[derive(Debug, Clone, Serialize)]
pub struct SyncFileChange {
    /// 相对于同步根目录的路径。
    pub path: String,
    /// 文件操作类型。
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
        if !self.dry_run {
            crate::error!("同步失败: {path}: {message}");
        }
        self.record_failure(path, &error, message);
    }

    /// 按路径排序变更、计划和失败记录。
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
