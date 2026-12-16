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

/// 触发文件传输或校验的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChangeKind {
    /// 目标端缺少该文件。
    New,
    /// 文件大小或修改时间有差异。
    SizeOrTime,
    /// 需要校验内容。
    Verify,
}

/// 同步操作作用的一侧。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncTarget {
    /// 本地文件系统。
    Local,
    /// 云端个人空间。
    Cloud,
}

/// 同步计划中针对单个路径的操作或冲突。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SyncAction {
    /// 上传本地文件。
    #[non_exhaustive]
    Upload {
        /// 相对于同步根目录的路径。
        rel_path: String,
        /// 本地完整路径。
        local_abs: PathBuf,
        /// 云端完整路径。
        remote_abs: String,
        /// 源文件字节数。
        size: u64,
        /// 计划传输的原因。
        change: ChangeKind,
        /// 需要被文件替换的云端目录标识。
        replace_directory_id: Option<String>,
    },
    /// 下载云端文件。
    #[non_exhaustive]
    Download {
        /// 相对于同步根目录的路径。
        rel_path: String,
        /// 云端完整路径。
        remote_abs: String,
        /// 本地完整路径。
        local_abs: PathBuf,
        /// 源文件字节数。
        size: u64,
        /// 计划传输的原因。
        change: ChangeKind,
        /// 云端修改时间，单位为 Unix 秒。
        cloud_mtime: Option<i64>,
    },
    /// 创建目录。
    #[non_exhaustive]
    CreateDir {
        /// 相对于同步根目录的路径。
        rel_path: String,
        /// 执行操作的一侧。
        target: SyncTarget,
        /// 目标完整路径。
        target_abs: String,
    },
    /// 删除目标端的多余条目。
    #[non_exhaustive]
    Delete {
        /// 相对于同步根目录的路径。
        rel_path: String,
        /// 执行操作的一侧。
        target: SyncTarget,
        /// 目标完整路径。
        target_abs: String,
    },
    /// 无需更改。
    #[non_exhaustive]
    Skip {
        /// 相对于同步根目录的路径。
        rel_path: String,
    },
    /// 两侧条目冲突，无法自动处理。
    #[non_exhaustive]
    Conflict {
        /// 相对于同步根目录的路径。
        rel_path: String,
        /// 冲突说明。
        reason: &'static str,
    },
}

/// 同步执行或预览的汇总计数。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SyncSummary {
    /// 传输的文件数。
    pub transferred: usize,
    /// 跳过的条目数。
    pub skipped: usize,
    /// 删除的条目数。
    pub deleted: usize,
    /// 新建的目录数。
    pub created_dirs: usize,
    /// 失败的操作数。
    pub failed: usize,
    /// 传输的总字节数。
    pub bytes: u64,
}

impl SyncAction {
    /// 相对于同步根目录的路径。
    pub fn relative_path(&self) -> &str {
        match self {
            Self::Upload { rel_path, .. }
            | Self::Download { rel_path, .. }
            | Self::CreateDir { rel_path, .. }
            | Self::Delete { rel_path, .. }
            | Self::Skip { rel_path }
            | Self::Conflict { rel_path, .. } => rel_path,
        }
    }
    /// 计划上传或下载的文件大小，其他操作返回 None。
    pub fn size(&self) -> Option<u64> {
        match self {
            Self::Upload { size, .. } | Self::Download { size, .. } => Some(*size),
            _ => None,
        }
    }
    /// 操作是否因冲突而无法执行。
    pub fn is_conflict(&self) -> bool {
        matches!(self, Self::Conflict { .. })
    }
}
