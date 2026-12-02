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

pub(super) fn is_recovery_name(name: &str) -> bool {
    name.starts_with(SYNC_UPLOAD_PREFIX) || name.starts_with(UPLOAD_BACKUP_PREFIX)
}

pub(super) fn is_recovery_path(path: &str) -> bool {
    path.split('/').any(is_recovery_name)
}
