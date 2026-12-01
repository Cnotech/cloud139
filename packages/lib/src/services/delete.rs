//! 将云端条目移入回收站。

use super::directory as dirs;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::utils::remote_path;

/// 将云端文件或目录移入回收站。目录要求 `recursive` 为 `true`，根目录不可删除。
pub(crate) async fn remove(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    path: &str,
    recursive: bool,
) -> Result<(), ClientError> {
    let path = remote_path::non_root(path)?;
    let personal = PersonalClient::connect(config, client, ListingRetry::None).await?;
    let (entry, _) = dirs::resolve_entry(&personal, &path).await?;
    if entry.folder && !recursive {
        return Err(ClientError::RecursiveRemoveRequired);
    }
    personal.trash(&entry.id).await?;
    Ok(())
}
