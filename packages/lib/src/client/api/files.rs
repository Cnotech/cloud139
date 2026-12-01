use super::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::debug;
use crate::error::ClientError;
use crate::models::files::QueryFileData;

/// 按个人云文件 ID 查询条目详情。
pub(crate) async fn get_personal_file_detail(
    config: &Config,
    file_id: &str,
) -> Result<QueryFileData, ClientError> {
    let config = PersonalConfig::new(config)?;
    debug!("查询个人云文件详情 file_id={}", file_id);
    let client = HttpClientWrapper::new()?;
    let personal = PersonalClient::connect(config, &client, ListingRetry::None).await?;
    personal.file_detail_for_test(file_id).await
}

/// 按云端路径查找条目 ID。根路径 `/` 返回空字符串。
pub(crate) async fn get_file_id_by_path(
    config: &Config,
    path: &str,
) -> Result<String, ClientError> {
    let config = PersonalConfig::new(config)?;
    let normalized = crate::utils::remote_path::normalize(path)?;
    let path = normalized.as_str();
    if path == "/" {
        debug!("云端根路径返回空文件 ID");
        return Ok(String::new());
    }

    let client = HttpClientWrapper::new()?;
    let listing = PersonalClient::connect(config, &client, ListingRetry::None).await?;
    listing
        .resolve_path(path)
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
