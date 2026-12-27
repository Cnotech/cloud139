//! 复制、移动、重命名和上传共用的同名冲突规则。
use crate::error::ClientError;
use crate::utils::remote_path;

/// 复制、移动、重命名和上传时的同名处理策略。涉及目录的同名冲突始终报错。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConflictPolicy {
    /// 遇到同名条目时返回错误。
    #[default]
    Reject,
    /// 同名双方都是普通文件时允许提交，由云端决定实际名称，不保证覆盖。
    AllowFileConflict,
}

/// 仅两个普通文件之间的同名冲突可通过允许冲突来继续。
pub(super) fn check_conflict(
    parent: &str,
    name: &str,
    source_is_dir: bool,
    existing_is_dir: bool,
    policy: ConflictPolicy,
) -> Result<(), ClientError> {
    if source_is_dir || existing_is_dir {
        return Err(ClientError::new(
            crate::ClientErrorDetail::DirectoryConflict {
                path: remote_path::cloud_child_path(parent, name),
                existing_is_dir,
            },
        ));
    }
    match policy {
        ConflictPolicy::Reject => {
            let path = remote_path::cloud_child_path(parent, name);
            Err(ClientError::new(crate::ClientErrorDetail::FileConflict {
                path,
            }))
        }
        ConflictPolicy::AllowFileConflict => Ok(()),
    }
}
