//! 在原目录中重命名云端条目。

use super::conflict::{ConflictPolicy, check_conflict};
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::Target;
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
    let personal = PersonalClient::connect(config, client, ListingRetry::None).await?;
    let (source, entry, siblings) = match source {
        Target::Id(id) => {
            let found = personal.locate(&id).await?;
            if found.item.name.as_deref() == Some(target) {
                return Ok(false);
            }
            let siblings = personal.list_files(&found.parent_id).await?;
            if !siblings
                .iter()
                .any(|item| item.file_id.as_deref() == Some(&id) && item.name == found.item.name)
            {
                return Err(crate::error::invalid("云端条目已变更"));
            }
            (found.path, found.item, siblings)
        }
        Target::Path(source) => {
            if source.rsplit('/').next() == Some(target) {
                super::entry::resolve_path(&personal, &source).await?;
                return Ok(false);
            }
            let (entry, siblings) = personal.resolve_path_with_siblings(&source).await?;
            (source, entry.ok_or(ClientError::FileNotFound)?, siblings)
        }
    };
    if let Some(conflict) = siblings
        .iter()
        .find(|item| item.name.as_deref() == Some(target))
    {
        let (parent, _) = source
            .rsplit_once('/')
            .ok_or(ClientError::InvalidSourcePath)?;
        check_conflict(
            parent,
            target,
            entry.is_folder(),
            conflict.is_folder(),
            policy,
        )?;
    }
    let id = entry.file_id.ok_or(ClientError::InvalidFilePath)?;
    personal.rename(&id, target).await?;
    Ok(true)
}
