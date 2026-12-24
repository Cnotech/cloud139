//! 复制、移动、重命名和上传共用的同名冲突规则。
use crate::error::ClientError;
use crate::utils::remote_path;

/// 仅两个普通文件之间的同名冲突可通过允许冲突来继续。
pub(super) fn check_conflict(
    parent: &str,
    name: &str,
    source_is_dir: bool,
    existing_is_dir: bool,
    allow_file_conflict: bool,
) -> Result<(), ClientError> {
    if source_is_dir || existing_is_dir {
        return Err(ClientError::DirectoryConflict {
            path: remote_path::cloud_child_path(parent, name),
            existing_is_dir,
        });
    }
    if !allow_file_conflict {
        let path = remote_path::cloud_child_path(parent, name);
        return Err(ClientError::ForceRequired.context(format!("远程目标文件 {path}")));
    }
    Ok(())
}
