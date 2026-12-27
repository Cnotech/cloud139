//! 在原目录中重命名云端条目。

use super::conflict::{ConflictPolicy, check_conflict};
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::{Entry, Target, ThumbnailMode, check_id};
use crate::utils::remote_path;

/// 重命名后的云端条目。发生同名冲突时，服务端可能分配其他名称。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RenameResult {
    /// 已提交改名请求。原名与请求名相同时为 false。
    pub changed: bool,
    /// 已核实身份的结果，包含实际名称和完整路径。
    pub entry: Entry,
}

/// 在原目录中将 `source` 重命名为 `target`。`target` 是单个名称。
///
/// `ConflictPolicy::AllowFileConflict` 允许在两个文件同名时提交重命名。涉及目录的同名冲突会报错。
pub(crate) async fn rename(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    mut source: Target,
    target: &str,
    policy: ConflictPolicy,
) -> Result<RenameResult, ClientError> {
    remote_path::validate_name(target).map_err(|error| error.context("远程新名称无效"))?;
    let personal = PersonalClient::connect(config, client, ListingRetry::None).await?;
    super::entry::locate_targets(&personal, std::slice::from_mut(&mut source)).await?;
    let (source, expected) = source.into_path()?;
    if source.rsplit('/').next() == Some(target) {
        let entry = super::entry::resolve_path(&personal, &source).await?;
        check_id(expected.as_deref(), &entry.id)?;
        return Ok(RenameResult {
            changed: false,
            entry,
        });
    }
    let (parent_id, item, conflict) = personal.resolve_rename(&source, target).await?;
    let parent = remote_path::parent(&source);
    let original = Entry::from_personal(item, ThumbnailMode::None, Some(parent))?;
    check_id(expected.as_deref(), &original.id)?;
    if let Some(conflict) = conflict {
        check_conflict(
            parent,
            target,
            original.is_folder(),
            conflict.is_folder(),
            policy,
        )?;
    }
    let updated = personal
        .rename(&original.id, target)
        .await?
        .ok_or_else(|| ClientError::api("缺少重命名回执".into()).uncertain())?;
    if updated.parent_id.as_deref() != Some(&parent_id) {
        return Err(ClientError::entry_changed("重命名回执的父目录不匹配").uncertain());
    }
    let entry = Entry::from_personal(updated, ThumbnailMode::None, Some(parent))
        .map_err(ClientError::uncertain)?;
    if entry.id != original.id || entry.kind != original.kind {
        return Err(ClientError::entry_changed("重命名回执的标识或类型不匹配").uncertain());
    }
    Ok(RenameResult {
        changed: true,
        entry,
    })
}
