use super::scan::CloudSyncScan;
use crate::error::ClientError;
use crate::models::sync_item::{ChangeKind, SyncAction};
use crate::utils::retry::RetryError;
use serde::Serialize;

/// 预览和正式执行共用的统计与可选路径明细。即使没有路径明细，也保留全部逐项失败。
/// 已发布后又发生清理错误的操作可能同时计入变更和失败。
#[non_exhaustive]
#[must_use = "请检查同步是否存在部分失败"]
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncOutcome {
    /// 源文件总数。
    pub objects: usize,
    /// 上传文件数。
    pub uploaded: usize,
    /// 下载文件数。
    pub downloaded: usize,
    /// 跳过的文件数。
    pub skipped: usize,
    // 已有目录和仅存在于目标端的保留条目不计入源文件统计。
    #[serde(skip)]
    pub(super) skipped_other: usize,
    /// 新建目录数。
    pub created_dirs: usize,
    /// 删除文件数，包含被替换目录中的文件。
    pub deleted: usize,
    /// 删除目录数，包含被替换的目录及其所有子目录。
    pub deleted_dirs: usize,
    /// 文件替换同名目录的次数，已计入上传和删除目录。
    pub replaced_dirs: usize,
    /// 预览时尚待内容校验的文件数，不计入确定上传。
    pub pending_verify: usize,
    /// 是否启用内容校验。
    pub verify: bool,
    /// 因冲突、失败或取消未执行的计划动作数，不含正常跳过项。
    pub unexecuted: usize,
    /// 上传和下载的文件总字节数，不含待校验项，超过 u64 上限时饱和。
    pub bytes: u64,
    /// 缺少可比较哈希的文件数。
    pub hash_missing: usize,
    /// 同步耗时，单位为秒。
    pub seconds: f64,
    /// 失败明细。
    pub failures: Vec<SyncFailure>,
    /// 是否仅预览。
    pub dry_run: bool,
    /// 已确认的文件和目录变更。
    pub changes: Vec<SyncChange>,
    /// 预览时记录的文件和目录操作。
    pub plan: Vec<SyncChange>,
    /// 是否记录路径明细。关闭时 plan 和 changes 为空。
    pub track_paths: bool,
}

/// 单个路径的同步失败记录。
#[non_exhaustive]
#[derive(Debug, Clone, Serialize)]
pub struct SyncFailure {
    /// 失败的业务类别，供调用方决定如何恢复。
    pub kind: crate::ClientErrorKind,
    /// 相对于同步根目录的路径。
    pub path: String,
    /// 失败原因。
    pub error: String,
    /// 已发生的重试次数。
    pub retries: u32,
}

/// 报告中记录的条目操作类型。
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncOperation {
    /// 上传文件。
    Upload,
    /// 下载文件。
    Download,
    /// 删除条目。
    Delete,
    /// 校验内容。
    Verify,
    /// 创建目录。
    CreateDirectory,
    /// 删除或替换目录。
    DeleteDirectory,
}

/// 单个文件或目录的变更或计划。
#[non_exhaustive]
#[derive(Debug, Clone, Serialize)]
pub struct SyncChange {
    /// 相对于同步根目录的路径。
    pub path: String,
    /// 条目操作类型。
    pub action: SyncOperation,
}

impl SyncOutcome {
    /// 跳过的所有条目数，包括已有目录和仅存在于目标端的保留条目。
    pub fn skipped_entries(&self) -> usize {
        self.skipped + self.skipped_other
    }

    /// 已传输或预览时确定传输的文件数。
    pub fn transferred(&self) -> usize {
        self.uploaded + self.downloaded
    }
    /// 失败条数。
    pub fn failed(&self) -> usize {
        self.failures.len()
    }
    /// 是否无失败且没有被阻止的动作。
    pub fn is_success(&self) -> bool {
        self.failures.is_empty() && self.unexecuted == 0
    }

    pub(super) fn record_conflict(&mut self, path: &str, reason: &str) {
        if !self.dry_run {
            crate::error!("同步失败: {path}: {reason}");
        }
        self.failures.push(SyncFailure {
            kind: crate::ClientErrorKind::DirectoryConflict,
            path: path.to_owned(),
            error: reason.to_owned(),
            retries: 0,
        });
    }

    pub(super) fn new(dry_run: bool, track_paths: bool) -> Self {
        Self {
            dry_run,
            track_paths,
            ..Self::default()
        }
    }

    pub(crate) fn record_action(&mut self, action: &SyncAction, cloud: &CloudSyncScan) {
        if !matches!(action,SyncAction::Upload{change:ChangeKind::Verify,..} if self.dry_run) {
            self.bytes = self.bytes.saturating_add(action.size().unwrap_or(0));
        }
        match action {
            SyncAction::CreateDir { rel_path, .. } => {
                self.record(SyncOperation::CreateDirectory, rel_path)
            }
            SyncAction::Upload {
                rel_path,
                change: ChangeKind::Verify,
                ..
            } if self.dry_run => self.record(SyncOperation::Verify, rel_path),
            SyncAction::Upload {
                rel_path,
                replace_directory_id,
                ..
            } => {
                self.record(SyncOperation::Upload, rel_path);
                if replace_directory_id.is_some() {
                    self.replaced_dirs += 1;
                    self.record_delete(rel_path, false);
                    for path in cloud.descendant_directories(rel_path) {
                        self.record_delete(path, false);
                    }
                    for path in cloud.descendant_file_paths(rel_path) {
                        self.record_delete(path, true);
                    }
                }
            }
            SyncAction::Download { rel_path, .. } => self.record(SyncOperation::Download, rel_path),
            _ => {}
        }
    }

    pub(crate) fn record_delete(&mut self, path: &str, file: bool) {
        self.record(
            if file {
                SyncOperation::Delete
            } else {
                SyncOperation::DeleteDirectory
            },
            path,
        );
    }

    fn record(&mut self, action: SyncOperation, path: &str) {
        match action {
            SyncOperation::Upload => self.uploaded += 1,
            SyncOperation::Download => self.downloaded += 1,
            SyncOperation::Delete => self.deleted += 1,
            SyncOperation::Verify => self.pending_verify += 1,
            SyncOperation::CreateDirectory => self.created_dirs += 1,
            SyncOperation::DeleteDirectory => self.deleted_dirs += 1,
        }
        if self.track_paths {
            let entries = if self.dry_run {
                &mut self.plan
            } else {
                &mut self.changes
            };
            entries.push(SyncChange {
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
                    .map(ClientError::retries)
            })
            .unwrap_or(0);
        let kind = error
            .chain()
            .find_map(|e| e.downcast_ref::<ClientError>().map(ClientError::kind))
            .unwrap_or_else(|| {
                if error.chain().any(|e| e.is::<std::io::Error>()) {
                    crate::ClientErrorKind::Io
                } else {
                    crate::ClientErrorKind::Other
                }
            });
        self.failures.push(SyncFailure {
            kind,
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
    use super::SyncOutcome;
    use crate::error::ClientError;

    /// 同步失败里的 retries 要能读出上传步骤的实际重试次数。
    #[test]
    fn failure_retries_come_from_client_retry_count() {
        let mut report = SyncOutcome::default();
        let error = anyhow::Error::new(ClientError::api("完成上传失败".into()).retried(2))
            .context("同步上传 pack.bin 失败");
        report.record_failure("pack.bin", &error, format!("{error:#}"));
        assert_eq!(report.failures[0].retries, 2);
    }
}
