use chrono::{DateTime, FixedOffset, NaiveDateTime, Utc};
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
    pub items: Vec<PersonalEntry>,
    #[serde(rename = "totalCount")]
    pub total: Option<usize>,
    #[serde(rename = "nextPageCursor", default)]
    pub next_page_cursor: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PersonalEntry {
    #[serde(rename = "systemDir", default)]
    pub system_dir: Option<bool>,
    #[serde(rename = "parentFileId")]
    pub parent_id: Option<String>,
    #[serde(rename = "fileId", default)]
    pub file_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub size: Option<i64>,
    #[serde(rename = "type", default)]
    pub file_type: Option<PersonalEntryKind>,
    #[serde(rename = "createdAt", default)]
    #[allow(dead_code)]
    pub created_at: Option<String>,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: Option<String>,
    #[serde(rename = "thumbnailUrls", default)]
    pub thumbnail_urls: Option<Vec<PersonalThumbnail>>,
    #[serde(rename = "contentHash", default)]
    pub content_hash: Option<String>,
    #[serde(rename = "contentHashAlgorithm", default)]
    pub content_hash_algorithm: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PersonalEntryKind {
    File,
    Folder,
}

impl From<PersonalEntryKind> for super::entry::EntryKind {
    fn from(kind: PersonalEntryKind) -> Self {
        match kind {
            PersonalEntryKind::File => Self::File,
            PersonalEntryKind::Folder => Self::Folder,
        }
    }
}

impl PersonalEntry {
    pub(crate) fn content_sha256(&self) -> Option<String> {
        let hash = self.content_hash.as_deref()?.trim();
        let algorithm = self.content_hash_algorithm.as_deref()?.trim();
        let is_sha256 = algorithm.eq_ignore_ascii_case(protocol::CONTENT_HASH_SHA256);
        (is_sha256 && is_sha256_hex(hash)).then(|| hash.to_ascii_lowercase())
    }

    pub(crate) fn is_folder(&self) -> bool {
        self.file_type == Some(PersonalEntryKind::Folder)
    }
}

/// 优先使用服务端提供的时区；139 个人云无偏移的旧格式是北京时间（UTC+8）。
pub(crate) fn parse_personal_time(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.to_utc())
        .ok()
        .or_else(|| {
            [
                "%Y-%m-%dT%H:%M:%S%.f",
                "%Y-%m-%d %H:%M:%S%.f",
                "%Y%m%d%H%M%S",
            ]
            .into_iter()
            .find_map(|fmt| NaiveDateTime::parse_from_str(raw, fmt).ok())
            .and_then(|dt| {
                dt.and_local_timezone(FixedOffset::east_opt(8 * 3600)?)
                    .single()
            })
            .map(|dt| dt.to_utc())
        })
}

#[derive(Clone, Deserialize)]
pub(crate) struct PersonalThumbnail {
    pub style: Option<String>,
    pub url: Option<String>,
}

impl std::fmt::Debug for PersonalThumbnail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PersonalThumbnail").finish_non_exhaustive()
    }
}
