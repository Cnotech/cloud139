//! 将云端条目移入回收站。

use super::directory as dirs;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::utils::remote_path;

/// 已校验路径和递归权限的回收目标。放弃此值不会移除任何条目。
#[must_use]
pub struct PendingRemoval<'a> {
    personal: PersonalClient<'a>,
    path: String,
    entry: dirs::RemoteEntry,
}

impl PendingRemoval<'_> {
    /// 查找目标时使用的规范化云端路径。
    pub fn path(&self) -> &str {
        &self.path
    }

    /// 目标是否为目录。
    pub fn is_directory(&self) -> bool {
        self.entry.folder
    }

    /// 按准备时查到的条目 ID 移入回收站并等待云端确认完成，不重新按路径查找。
    pub async fn execute(self) -> Result<(), ClientError> {
        self.personal.trash(&self.entry.id).await
    }
}

pub(crate) async fn prepare<'a>(
    config: PersonalConfig<&'a Config>,
    client: &'a HttpClientWrapper,
    path: &str,
    recursive: bool,
) -> Result<PendingRemoval<'a>, ClientError> {
    let path = remote_path::non_root(path)?;
    let personal = PersonalClient::connect(config, client, ListingRetry::None).await?;
    let (entry, _) = dirs::resolve_entry(&personal, &path).await?;
    if entry.folder && !recursive {
        return Err(ClientError::RecursiveRemoveRequired);
    }
    Ok(PendingRemoval {
        personal,
        path,
        entry,
    })
}
