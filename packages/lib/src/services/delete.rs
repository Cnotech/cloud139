//! 将云端条目移入回收站。

use super::entry::{ResolvedEntry, resolve_entry};
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::{Entry, Target};

/// 将云端条目移入回收站时的选项。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct RemoveOptions {
    /// 允许将目录及其内容一并移入回收站。
    pub recursive: bool,
}

impl RemoveOptions {
    /// 允许递归移除目录。
    #[must_use]
    pub fn with_recursive(mut self, recursive: bool) -> Self {
        self.recursive = recursive;
        self
    }
}

/// 已校验路径和递归权限的回收目标。放弃此值不会移除任何条目。
#[must_use]
pub struct PendingRemoval<'a> {
    personal: PersonalClient<'a>,
    path: String,
    entry: Entry,
}

impl PendingRemoval<'_> {
    /// 查找目标时使用的规范化云端路径。
    pub fn path(&self) -> &str {
        &self.path
    }

    /// 目标是否为目录。
    pub fn is_directory(&self) -> bool {
        self.entry.is_folder()
    }

    /// 按准备时查到的条目 ID 移入回收站并等待云端确认完成，不重新按路径查找。
    pub async fn execute(self) -> Result<(), ClientError> {
        self.personal.trash(&self.entry.id).await
    }
}

pub(crate) async fn prepare<'a>(
    config: PersonalConfig<&'a Config>,
    client: &'a HttpClientWrapper,
    target: Target,
    recursive: bool,
) -> Result<PendingRemoval<'a>, ClientError> {
    let personal = PersonalClient::connect(config, client, ListingRetry::None).await?;
    let mut target = target;
    super::entry::locate_targets(&personal, std::slice::from_mut(&mut target)).await?;
    let ResolvedEntry { path, entry } = resolve_entry(&personal, target).await?;
    if entry.is_folder() && !recursive {
        return Err(ClientError::new(
            crate::ClientErrorDetail::RecursiveRemoveRequired,
        ));
    }
    Ok(PendingRemoval {
        personal,
        path,
        entry,
    })
}
