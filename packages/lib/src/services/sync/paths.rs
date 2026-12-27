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
        (SyncEndpoint::Local(_), SyncEndpoint::Local(_)) => Err(ClientError::new(
            crate::ClientErrorDetail::InvalidSyncEndpoints { both_remote: false },
        )),
        (SyncEndpoint::Cloud(_), SyncEndpoint::Cloud(_)) => Err(ClientError::new(
            crate::ClientErrorDetail::InvalidSyncEndpoints { both_remote: true },
        )),
    }
}

pub(super) const SYNC_UPLOAD_PREFIX: &str = ".cloud139-upload-";
pub(super) const UPLOAD_BACKUP_PREFIX: &str = ".cloud139-backup-";
/// 上传临时副本名里的随机部分长度（生成与识别共用）。
pub(super) const SYNC_UPLOAD_RANDOM_LEN: usize = 24;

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

/// 是否是同步实际生成的上传临时副本名：前缀 + 24 位 ASCII 字母数字。
///
/// 同前缀的目录、以及不符合生成格式的其它名字都不是同步创建的，
/// 不能当作临时副本回收，必须继续按普通条目保护。
pub(super) fn is_upload_temp_name(name: &str) -> bool {
    name.strip_prefix(SYNC_UPLOAD_PREFIX).is_some_and(|suffix| {
        suffix.len() == SYNC_UPLOAD_RANDOM_LEN
            && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

pub(super) fn is_reserved_path(path: &str) -> bool {
    path.split('/').any(is_reserved_name)
}

pub(super) fn is_recovery_path(path: &str) -> bool {
    path.split('/').any(is_recovery_name)
}

#[cfg(test)]
mod tests {
    use super::is_upload_temp_name;

    /// 只认同步实际生成的格式：前缀 + 24 位 ASCII 字母数字。
    #[test]
    fn upload_temp_name_matches_only_the_generated_format() {
        assert!(is_upload_temp_name(
            ".cloud139-upload-A1b2C3d4E5f6G7h8I9j0K1l2"
        ));
        assert!(is_upload_temp_name(
            ".cloud139-upload-1234567890abcdefghijklmn"
        ));
        // 23 位、25 位、符号、非 ASCII 字节都不是生成格式。
        assert!(!is_upload_temp_name(
            ".cloud139-upload-A1b2C3d4E5f6G7h8I9j0K1l"
        ));
        assert!(!is_upload_temp_name(
            ".cloud139-upload-A1b2C3d4E5f6G7h8I9j0K1l23"
        ));
        assert!(!is_upload_temp_name(
            ".cloud139-upload-A1b2C3d4E5f6G7h8I9j0K1l-"
        ));
        assert!(!is_upload_temp_name(
            ".cloud139-upload-A1b2C3d4E5f6G7h8I9j0K中"
        ));
        assert!(!is_upload_temp_name(
            ".cloud139-backup-A1b2C3d4E5f6G7h8I9j0K1l2"
        ));
        assert!(!is_upload_temp_name(".cloud139-upload-"));
    }
}
