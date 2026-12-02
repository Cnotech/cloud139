use chrono::NaiveDateTime;
use serde::Deserialize;

use super::common::BaseResp;
use crate::protocol;
use crate::utils::crypto::is_sha256_hex;

#[derive(Debug, Deserialize)]
pub(crate) struct PersonalListResp {
    #[serde(flatten)]
    pub base: BaseResp,
    #[serde(default)]
    pub data: Option<PersonalListData>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PersonalListData {
    pub items: Vec<PersonalFileItem>,
    #[serde(rename = "nextPageCursor", default)]
    pub next_page_cursor: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PersonalFileItem {
    #[serde(rename = "fileId", default)]
    pub file_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub size: Option<i64>,
    #[serde(rename = "type", default)]
    pub file_type: Option<PersonalFileType>,
    #[serde(rename = "createdAt", default)]
    #[allow(dead_code)]
    pub created_at: Option<String>,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: Option<String>,
    #[serde(rename = "thumbnailUrls", default)]
    #[allow(dead_code)]
    pub thumbnail_urls: Option<Vec<PersonalThumbnail>>,
    #[serde(rename = "contentHash", default)]
    pub content_hash: Option<String>,
    #[serde(rename = "contentHashAlgorithm", default)]
    pub content_hash_algorithm: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PersonalFileType {
    File,
    Folder,
}

impl PersonalFileItem {
    pub(crate) fn content_sha256(&self) -> Option<String> {
        let hash = self.content_hash.as_deref()?.trim();
        let algorithm = self.content_hash_algorithm.as_deref()?.trim();
        let is_sha256 = algorithm.eq_ignore_ascii_case(protocol::CONTENT_HASH_SHA256);
        (is_sha256 && is_sha256_hex(hash)).then(|| hash.to_ascii_lowercase())
    }

    pub(crate) fn is_folder(&self) -> bool {
        self.file_type == Some(PersonalFileType::Folder)
    }
}

/// 将个人云列表中的时间统一为日期和时分秒。
pub(crate) fn parse_personal_time(time_str: &str) -> String {
    if time_str.is_empty() {
        return String::new();
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(time_str) {
        return dt.format("%Y-%m-%d %H:%M:%S").to_string();
    }
    if let Ok(dt) = NaiveDateTime::parse_from_str(time_str, "%Y-%m-%dT%H:%M:%S%.f") {
        return dt.format("%Y-%m-%d %H:%M:%S").to_string();
    }
    time_str.to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PersonalThumbnail {
    #[cfg_attr(not(test), allow(dead_code))]
    pub style: Option<String>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub url: Option<String>,
}
