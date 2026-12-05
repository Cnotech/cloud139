use crate::error::ClientError;
use crate::models::sync_item::{SyncDirection, SyncEndpoint};
use crate::utils::remote_path;
use std::path::{Path, PathBuf};

pub(super) fn normalize_sync_endpoint(endpoint: SyncEndpoint) -> Result<SyncEndpoint, ClientError> {
    match endpoint {
        SyncEndpoint::Cloud(path) => Ok(SyncEndpoint::Cloud(remote_path::normalize(&path)?)),
        local => Ok(local),
    }
}

pub(super) fn rel_to_local(root: &Path, rel_path: &str) -> PathBuf {
    rel_path
        .split('/')
        .filter(|part| !part.is_empty())
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

pub(crate) fn sync_direction(
    src: &SyncEndpoint,
    dest: &SyncEndpoint,
) -> Result<SyncDirection, ClientError> {
    match (src, dest) {
        (SyncEndpoint::Local(_), SyncEndpoint::Cloud(_)) => Ok(SyncDirection::LocalToCloud),
        (SyncEndpoint::Cloud(_), SyncEndpoint::Local(_)) => Ok(SyncDirection::CloudToLocal),
        (SyncEndpoint::Local(_), SyncEndpoint::Local(_)) => {
            Err(ClientError::InvalidSyncEndpoints { both_remote: false })
        }
        (SyncEndpoint::Cloud(_), SyncEndpoint::Cloud(_)) => {
            Err(ClientError::InvalidSyncEndpoints { both_remote: true })
        }
    }
}

pub(super) const SYNC_UPLOAD_PREFIX: &str = ".cloud139-upload-";
pub(super) const UPLOAD_BACKUP_PREFIX: &str = ".cloud139-backup-";

/// 同步自己保留的名称：上传中的临时副本与替换前的旧内容备份。
pub(super) fn is_reserved_name(name: &str) -> bool {
    name.starts_with(SYNC_UPLOAD_PREFIX) || name.starts_with(UPLOAD_BACKUP_PREFIX)
}

/// 旧内容的恢复副本：可能是旧内容唯一的远端副本，同步永远不删除。
///
/// 上传中的临时副本（`SYNC_UPLOAD_PREFIX`）不在此列：它只是还没发布的新内容，
/// 内容可以从本地重建，中断留下的由下一轮 `--delete` 回收。
pub(super) fn is_recovery_name(name: &str) -> bool {
    name.starts_with(UPLOAD_BACKUP_PREFIX)
}

pub(super) fn is_reserved_path(path: &str) -> bool {
    path.split('/').any(is_reserved_name)
}

pub(super) fn is_recovery_path(path: &str) -> bool {
    path.split('/').any(is_recovery_name)
}
