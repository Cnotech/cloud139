use super::common::BaseResp;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct DownloadUrlData {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(rename = "cdnUrl", default)]
    pub cdn_url: Option<String>,
    #[serde(rename = "fileName", default)]
    pub file_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DownloadUrlResp {
    #[serde(flatten)]
    pub base: BaseResp,
    pub data: Option<DownloadUrlData>,
}
