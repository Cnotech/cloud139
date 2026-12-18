//! 个人云回收站的分页查询和按标识批量操作。

use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::{ClientError, invalid};
use crate::models::file_item::EntryKind;
use crate::models::list::{PersonalFileType, parse_personal_time};
use crate::models::trash::TrashEntry;
use crate::protocol;
use chrono::{DateTime, Utc};
use std::collections::HashSet;

const DEFAULT_PAGE_SIZE: i32 = 100;
// 每次公开调用只提交一批，避免后续批次失败时无法判断已提交的范围。
const MAX_BATCH_SIZE: usize = 100;

/// 回收站分页参数，默认从第一页开始，每页请求 100 条。
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TrashListOptions {
    /// 上一页的 [`TrashPage::next_cursor`]，首次查询为 None。
    pub cursor: Option<String>,
    /// 每页请求的条目数，须大于零。实际条数由云端决定。
    pub page_size: i32,
}

impl Default for TrashListOptions {
    fn default() -> Self {
        Self {
            cursor: None,
            page_size: DEFAULT_PAGE_SIZE,
        }
    }
}

impl TrashListOptions {
    /// 使用上一页返回的非空游标。
    #[must_use]
    pub fn with_cursor(mut self, cursor: impl Into<String>) -> Self {
        self.cursor = Some(cursor.into());
        self
    }

    /// 指定每页请求的条目数。
    #[must_use]
    pub fn with_page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }
}

/// 回收站的一页顶层条目。目录及其内容作为一个条目返回。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct TrashPage {
    /// 本页条目。空页也可能有下一页。
    pub items: Vec<TrashItem>,
    /// 原样传给下一次查询，None 表示已到末页。
    pub next_cursor: Option<String>,
}

/// 回收站中的文件或目录。云端可能保留多个同名条目。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct TrashItem {
    /// 同一账号下用于还原或永久删除的条目标识。
    pub id: String,
    /// 条目名称，不含原路径。
    pub name: String,
    /// 文件或目录。
    pub kind: EntryKind,
    /// 文件大小（字节），缺失或无效时为 None。
    pub size: Option<u64>,
    /// 移入回收站的时间，未提供时区时按 UTC 解析。
    pub trashed_at: Option<DateTime<Utc>>,
    /// 云端返回的剩余保留天数，缺失或无效时为 None。
    pub remaining_days: Option<u64>,
}

fn valid_id(id: &str) -> bool {
    protocol::is_non_root_file_id(id) && id.trim() == id && id != "*"
}

impl TryFrom<TrashEntry> for TrashItem {
    type Error = ClientError;

    fn try_from(entry: TrashEntry) -> Result<Self, ClientError> {
        if !valid_id(&entry.file_id) {
            return Err(ClientError::api("回收站条目标识无效".into()));
        }
        Ok(Self {
            id: entry.file_id,
            name: entry.name,
            kind: match entry.file_type {
                PersonalFileType::File => EntryKind::File,
                PersonalFileType::Folder => EntryKind::Folder,
            },
            size: entry.size.and_then(|n| n.try_into().ok()),
            trashed_at: entry.trashed_at.as_deref().and_then(parse_personal_time),
            remaining_days: entry.remaining_time.and_then(|n| n.try_into().ok()),
        })
    }
}

pub(crate) async fn list(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    options: TrashListOptions,
) -> Result<TrashPage, ClientError> {
    if options.page_size < 1 {
        return Err(ClientError::InvalidPagination);
    }
    if options.cursor.as_deref() == Some("") {
        return Err(invalid("回收站首页请使用 None 作为游标"));
    }
    let client = PersonalClient::connect(config, http, ListingRetry::None).await?;
    let data = client
        .trash_page(options.cursor.as_deref(), options.page_size)
        .await?;
    Ok(TrashPage {
        items: data
            .items
            .into_iter()
            .map(TrashItem::try_from)
            .collect::<Result<_, _>>()?,
        next_cursor: data.next_page_cursor,
    })
}

fn validate_ids(ids: &[String]) -> Result<HashSet<&str>, ClientError> {
    if ids.is_empty() {
        return Err(ClientError::NoSourceFiles);
    }
    if ids.len() > MAX_BATCH_SIZE {
        return Err(invalid(format!(
            "每次最多处理 {MAX_BATCH_SIZE} 个回收站条目"
        )));
    }
    let mut unique = HashSet::with_capacity(ids.len());
    for id in ids {
        if !valid_id(id) {
            return Err(ClientError::InvalidFilePath);
        }
        if !unique.insert(id.as_str()) {
            return Err(invalid("回收站条目标识重复"));
        }
    }
    Ok(unique)
}

pub(crate) async fn restore(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    ids: &[String],
) -> Result<(), ClientError> {
    validate_ids(ids)?;
    let client = PersonalClient::connect(config, http, ListingRetry::None).await?;
    client.restore_from_trash(ids).await
}

pub(crate) async fn purge(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    ids: &[String],
) -> Result<(), ClientError> {
    let mut pending = validate_ids(ids)?;
    let client = PersonalClient::connect(config, http, ListingRetry::None).await?;
    // 永久删除走文件端点。先核对整批标识，避免直接提交普通文件或已还原条目。
    let mut cursor = None;
    let mut seen = HashSet::new();
    loop {
        let page = client
            .trash_page(cursor.as_deref(), DEFAULT_PAGE_SIZE)
            .await?;
        for entry in page.items {
            pending.remove(entry.file_id.as_str());
        }
        if pending.is_empty() {
            return client.purge_from_trash(ids).await;
        }
        let Some(next) = page.next_page_cursor else {
            return Err(ClientError::FileNotFound);
        };
        if !seen.insert(next.clone()) {
            return Err(ClientError::api("回收站分页游标重复".into()));
        }
        cursor = Some(next);
    }
}
