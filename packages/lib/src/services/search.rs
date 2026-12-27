//! 按名称搜索个人云目录中的所有后代。

use crate::client::api::search::search_page;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::{ClientError, invalid};
use crate::models::entry::{EntryKind, EntryRef, Target};
use crate::models::list::parse_personal_time;
use crate::models::search::SearchEntryResponse;
use crate::utils::remote_path;
use chrono::{DateTime, Utc};
use std::ops::RangeInclusive;

/// 搜索分页选项，默认请求第 1 页，每页 100 项。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct SearchOptions {
    /// 从 1 开始的页码。
    pub page: i32,
    /// 每页数量，范围 1 到 100。
    pub page_size: i32,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 100,
        }
    }
}

impl SearchOptions {
    /// 页码从 1 起。请求前校验页码与每页数量之积不超过 i32 上限。
    #[must_use]
    pub fn with_page(mut self, page: i32) -> Self {
        self.page = page;
        self
    }
    /// 每页 1 到 100 项，默认 100。
    #[must_use]
    pub fn with_page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }

    /// 本地校验关键词、目录路径和分页区间，不访问云端。
    pub fn validate<'r>(
        &self,
        keyword: &str,
        path: impl Into<EntryRef<'r>>,
    ) -> Result<(), ClientError> {
        self.prepare(keyword, path.into()).map(|_| ())
    }

    fn prepare(
        &self,
        keyword: &str,
        path: EntryRef<'_>,
    ) -> Result<(Target, RangeInclusive<i32>), ClientError> {
        if keyword.trim().is_empty() {
            return Err(invalid("搜索关键词不能为空"));
        }
        if self.page < 1 || self.page_size < 1 {
            return Err(ClientError::new(
                crate::ClientErrorDetail::InvalidPagination,
            ));
        }
        if self.page_size > 100 {
            return Err(invalid("搜索每页数量不能超过 100"));
        }
        let stop = self
            .page
            .checked_mul(self.page_size)
            .ok_or_else(|| invalid("搜索分页范围过大"))?;
        let path = Target::new(path)?;
        Ok((path, stop - self.page_size + 1..=stop))
    }
}

/// 搜索结果的一页，保留服务端返回的顺序和同名条目。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SearchPage {
    /// 规范化后的搜索起点。
    pub path: String,
    /// 服务端返回的匹配总数。
    pub total: u64,
    /// 本页命中的文件和目录。
    pub items: Vec<SearchEntry>,
}

/// 一个搜索结果。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SearchEntry {
    /// 完整云端路径，可用于下载或列目录。
    pub path: String,
    /// 文件或目录名。
    pub name: String,
    /// 条目类型。
    pub kind: EntryKind,
    /// 文件大小，单位为字节。
    pub size: Option<u64>,
    /// 修改时间，按 UTC 表示。
    pub modified: Option<DateTime<Utc>>,
}

impl SearchEntry {
    fn from_row(row: SearchEntryResponse, scope: &str) -> Result<Self, ClientError> {
        remote_path::validate_name(&row.name)?;
        let base = remote_path::normalize(&row.name_path)?;
        if row.name_path.trim_end_matches('/') != base.trim_end_matches('/')
            || !row.name_path.starts_with('/')
        {
            return Err(ClientError::api("搜索结果路径无效".into()));
        }
        // 文件的 namePath 只含父目录，目录的 namePath 已包含自身。
        let (kind, path) = match row.kind.as_str() {
            "1" => (
                EntryKind::File,
                remote_path::cloud_child_path(&base, &row.name),
            ),
            "2" if base.rsplit('/').next() == Some(&row.name) => (EntryKind::Folder, base),
            _ => return Err(ClientError::api("搜索结果类型或目录名称异常".into())),
        };
        if !path
            .strip_prefix(scope.trim_end_matches('/'))
            .is_some_and(|rest| rest.starts_with('/'))
        {
            return Err(ClientError::api("搜索结果超出指定目录".into()));
        }
        Ok(Self {
            path,
            name: row.name,
            kind,
            size: row.size.and_then(|n| n.try_into().ok()),
            modified: row.updated_at.as_deref().and_then(parse_personal_time),
        })
    }
}

pub(crate) async fn search(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    route_url: &str,
    keyword: &str,
    path: EntryRef<'_>,
    options: SearchOptions,
) -> Result<SearchPage, ClientError> {
    let (path, window) = options.prepare(keyword, path)?;
    let (path, total, rows) = search_page(config, http, route_url, path, keyword, window).await?;
    let items = rows
        .into_iter()
        .map(|row| SearchEntry::from_row(row, &path))
        .collect::<Result<_, _>>()?;
    Ok(SearchPage { path, total, items })
}
