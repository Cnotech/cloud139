use std::path::PathBuf;

/// 同步的本地或云端端点。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncEndpoint {
    /// 本地文件或目录。
    Local(PathBuf),
    /// 以斜杠分隔的云端目录路径。
    Cloud(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncDirection {
    LocalToCloud,
    CloudToLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncEntryKind {
    File,
    Directory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileEntry {
    pub rel_path: String,
    pub size: u64,
    pub mtime: Option<i64>,
    pub kind: SyncEntryKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    New,
    SizeOrTime,
    Verify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncTarget {
    Local,
    Cloud,
}

/// 同步计划中针对单个路径的操作或冲突。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncAction {
    Upload {
        rel_path: String,
        local_abs: PathBuf,
        remote_abs: String,
        size: u64,
        change: ChangeKind,
        replace_directory_id: Option<String>,
    },
    Download {
        rel_path: String,
        remote_abs: String,
        local_abs: PathBuf,
        size: u64,
        change: ChangeKind,
        cloud_mtime: Option<i64>,
    },
    CreateDir {
        rel_path: String,
        target: SyncTarget,
        target_abs: String,
    },
    Delete {
        rel_path: String,
        target: SyncTarget,
        target_abs: String,
    },
    Skip {
        rel_path: String,
    },
    Conflict {
        rel_path: String,
        reason: &'static str,
    },
}

/// 同步执行或预览的汇总计数。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncSummary {
    pub transferred: usize,
    pub skipped: usize,
    pub deleted: usize,
    pub created_dirs: usize,
    pub failed: usize,
    pub bytes: u64,
}
