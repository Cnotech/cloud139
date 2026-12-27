//! 在原目录中重命名云端条目。

use super::conflict::{ConflictPolicy, check_conflict};
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::{Target, check_id};
use crate::utils::remote_path;

/// 在原目录中将 `source` 重命名为 `target`。`target` 是单个名称。
///
/// `ConflictPolicy::AllowFileConflict` 允许在两个文件同名时提交重命名。涉及目录的同名冲突会报错。
pub(crate) async fn rename(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    source: Target,
    target: &str,
    policy: ConflictPolicy,
) -> Result<bool, ClientError> {
    remote_path::validate_name(target).map_err(|error| error.context("远程新名称无效"))?;
    let mut source = source.with_policy(client.id_lookup_policy)?;
    let personal = PersonalClient::connect(config, client, ListingRetry::None).await?;
    super::entry::locate_targets(&personal, std::slice::from_mut(&mut source)).await?;
    let (source, expected) = source.into_path()?;
    if source.rsplit('/').next() == Some(target) {
        let entry = super::entry::resolve_path(&personal, &source).await?;
        check_id(expected.as_deref(), &entry.id)?;
        return Ok(false);
    }
    let (entry, siblings) = personal.resolve_path_with_siblings(&source).await?;
    let entry = entry.ok_or(ClientError::new(crate::ClientErrorDetail::FileNotFound))?;
    check_id(
        expected.as_deref(),
        entry
            .file_id
            .as_deref()
            .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?,
    )?;
    if let Some(conflict) = siblings
        .iter()
        .find(|item| item.name.as_deref() == Some(target))
    {
        let (parent, _) = source.rsplit_once('/').ok_or(ClientError::new(
            crate::ClientErrorDetail::InvalidSourcePath,
        ))?;
        check_conflict(
            parent,
            target,
            entry.is_folder(),
            conflict.is_folder(),
            policy,
        )?;
    }
    let id = entry
        .file_id
        .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
    personal.rename(&id, target).await?;
    Ok(true)
}
