use super::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;

/// 按云端路径查找列表条目的 ID。
pub(crate) async fn get_file_id_by_path(
    config: &Config,
    path: &str,
) -> Result<String, ClientError> {
    let config = PersonalConfig::new(config)?;
    let normalized = crate::utils::remote_path::normalize(path)?;
    let client = HttpClientWrapper::new()?;
    let listing = PersonalClient::connect(config, &client, ListingRetry::None).await?;
    listing
        .resolve_path(&normalized)
        .await?
        .and_then(|item| item.file_id)
        .ok_or(ClientError::InvalidFilePath)
}

/// 按个人云文件 ID 获取下载链接。
pub(crate) async fn get_personal_download_link(
    config: &Config,
    file_id: &str,
) -> Result<String, ClientError> {
    let config = PersonalConfig::new(config)?;
    let client = HttpClientWrapper::new()?;
    let personal = PersonalClient::connect(config, &client, ListingRetry::None).await?;
    personal.download_link(file_id).await.map(|link| link.url)
}
