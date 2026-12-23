//! 云端目录的分页列表和递归列表。

use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::listing::{DirectoryCursor, ListPageOptions};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::debug;
use crate::error::ClientError;
use crate::models::file_item::{EntryKind, FileId, FileItem, Thumbnails};
use crate::models::list::{PersonalFileItem, parse_personal_time};
use crate::protocol;
use crate::utils::remote_path;

const DEFAULT_PAGE_SIZE: i32 = 100;

/// 单个云端目录的列表结果。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ListResult {
    /// 规范化后的云端目录路径。
    pub path: String,
    /// 该目录直属条目的总数。
    pub total: i32,
    /// 本次返回的条目。
    pub items: Vec<FileItem>,
}

/// 仅对本次读取的直属条目请求指定规格。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThumbnailMode {
    /// 不请求缩略图。
    #[default]
    None,
    /// 请求 Small 和 Large。
    Standard,
    /// 额外请求 Original。
    WithOriginal,
}

/// 列表分页参数，默认返回第一页的至多 100 条。
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct ListOptions {
    /// 从 `1` 开始的页码。
    pub page: i32,
    /// 每页条目数，必须大于 `0`。
    pub page_size: i32,
    /// 默认不请求缩略图。
    pub thumbnails: ThumbnailMode,
}

impl ListOptions {
    /// 检查普通列表的分页参数，不发起请求。
    pub fn validate(&self) -> Result<(), ClientError> {
        if self.page < 1 || self.page_size < 1 {
            return Err(ClientError::InvalidPagination);
        }
        Ok(())
    }

    /// 指定从 1 开始的页码。
    #[must_use]
    pub fn with_page(mut self, page: i32) -> Self {
        self.page = page;
        self
    }
    /// 指定每页条目数。
    #[must_use]
    pub fn with_page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }
    /// 选择此次请求的缩略图规格。
    #[must_use]
    pub fn with_thumbnails(mut self, thumbnails: ThumbnailMode) -> Self {
        self.thumbnails = thumbnails;
        self
    }
}

impl Default for ListOptions {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: DEFAULT_PAGE_SIZE,
            thumbnails: ThumbnailMode::default(),
        }
    }
}

/// 按游标翻页时的请求参数。默认每页请求 100 条，不请求缩略图。
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct ListPagesOptions {
    /// 每页请求的条目数，必须大于零。实际条数由服务端决定。
    pub page_size: i32,
    /// 各页使用的缩略图规格。
    pub thumbnails: ThumbnailMode,
}

impl Default for ListPagesOptions {
    fn default() -> Self {
        Self {
            page_size: DEFAULT_PAGE_SIZE,
            thumbnails: ThumbnailMode::default(),
        }
    }
}

impl ListPagesOptions {
    /// 指定每页请求的条目数。
    #[must_use]
    pub fn with_page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }

    /// 选择各页请求的缩略图规格。
    #[must_use]
    pub fn with_thumbnails(mut self, thumbnails: ThumbnailMode) -> Self {
        self.thumbnails = thumbnails;
        self
    }
}

fn file_id(id: Option<String>, folder: bool) -> Option<FileId> {
    id.filter(|value| !folder && protocol::is_non_root_file_id(value))
        .map(FileId)
}

fn map_item(item: PersonalFileItem, mode: ThumbnailMode) -> FileItem {
    let kind = if item.is_folder() {
        EntryKind::Folder
    } else {
        EntryKind::File
    };
    let modified = parse_personal_time(item.updated_at.as_deref().unwrap_or_default());
    let thumbnails = if kind == EntryKind::File && mode != ThumbnailMode::None {
        Thumbnails::from_urls(
            item.thumbnail_urls.unwrap_or_default(),
            mode == ThumbnailMode::WithOriginal,
        )
    } else {
        Thumbnails::default()
    };
    FileItem {
        id: file_id(item.file_id, kind == EntryKind::Folder),
        thumbnails,
        name: item.name.unwrap_or_default(),
        kind,
        size: item.size.and_then(|n| n.try_into().ok()),
        modified,
        content_hash: item.content_hash,
        content_hash_algorithm: item.content_hash_algorithm,
    }
}

/// 按服务端游标顺序读取直属条目。丢弃此对象可停止翻页。
pub struct ListPages<'a> {
    listing: PersonalClient<'a>,
    parent: String,
    cursor: DirectoryCursor,
    options: ListPageOptions,
    mode: ThumbnailMode,
}

impl<'a> ListPages<'a> {
    pub(crate) async fn new(
        config: PersonalConfig<&'a Config>,
        client: &'a HttpClientWrapper,
        path: &str,
        size: i32,
        mode: ThumbnailMode,
    ) -> Result<Self, ClientError> {
        if size < 1 {
            return Err(ClientError::InvalidPagination);
        }
        let listing = PersonalClient::connect(config, client, ListingRetry::None).await?;
        let parent = super::directory::directory_with_listing(&listing, path).await?;
        let thumbnails = match mode {
            ThumbnailMode::None => None,
            ThumbnailMode::Standard => Some(protocol::STANDARD_THUMBNAILS),
            ThumbnailMode::WithOriginal => Some(protocol::THUMBNAILS_WITH_ORIGINAL),
        };
        Ok(Self {
            listing,
            parent,
            cursor: DirectoryCursor::default(),
            options: ListPageOptions { size, thumbnails },
            mode,
        })
    }

    /// 最多发起一次分页请求。空页仍可能有后续页，返回 None 或错误后停止。
    pub async fn next_page(&mut self) -> Result<Option<Vec<FileItem>>, ClientError> {
        let page = self
            .cursor
            .next_page(&self.listing, &self.parent, self.options)
            .await?;
        Ok(page.map(|items| {
            items
                .into_iter()
                .map(|item| map_item(item, self.mode))
                .collect()
        }))
    }
}

pub(crate) async fn metadata(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    remote: &str,
) -> Result<FileItem, ClientError> {
    let path = remote_path::normalize(remote)?;
    if path == "/" {
        return Ok(FileItem {
            name: path,
            kind: EntryKind::Folder,
            id: None,
            size: None,
            modified: None,
            thumbnails: Thumbnails::default(),
            content_hash: None,
            content_hash_algorithm: None,
        });
    }
    let listing = PersonalClient::connect(config, client, ListingRetry::None).await?;
    let item = listing
        .resolve_path(&path)
        .await?
        .ok_or(ClientError::FileNotFound)?;
    Ok(map_item(item, ThumbnailMode::None))
}

pub(crate) async fn list_personal(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    path: &str,
    args: ListOptions,
) -> Result<ListResult, ClientError> {
    args.validate()?;
    let path = remote_path::normalize(path)?;
    let mut pages = ListPages::new(config, client, &path, args.page_size, args.thumbnails).await?;
    let page_size = args.page_size as usize;
    let start = (args.page as usize - 1).saturating_mul(page_size);
    let mut total: usize = 0;
    let mut items = Vec::new();
    while let Some(page) = pages.next_page().await? {
        let offset = start.saturating_sub(total);
        total += page.len();
        items.extend(page.into_iter().skip(offset).take(page_size - items.len()));
    }
    debug!("云端目录列表读取完成 count={} total={}", items.len(), total);
    Ok(ListResult {
        path,
        total: i32::try_from(total).map_err(|_| ClientError::Api("目录条目数超过范围".into()))?,
        items,
    })
}

pub(crate) async fn list_recursive(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    root: &str,
) -> Result<Vec<ListResult>, ClientError> {
    use super::directory as dirs;
    let root = remote_path::normalize(root)?;
    let entries = dirs::tree_normalized(config, client, root.clone()).await?;
    let mut grouped = std::collections::BTreeMap::<String, Vec<FileItem>>::new();
    grouped.insert(root, vec![]);
    for (entry, id) in entries {
        let (parent, name) = entry
            .path
            .rsplit_once('/')
            .ok_or(ClientError::InvalidFilePath)?;
        if entry.folder {
            grouped.entry(entry.path.clone()).or_default();
        }
        grouped
            .entry(if parent.is_empty() {
                "/".into()
            } else {
                parent.into()
            })
            .or_default()
            .push(FileItem {
                id: file_id(Some(id), entry.folder),
                name: name.into(),
                kind: if entry.folder {
                    EntryKind::Folder
                } else {
                    EntryKind::File
                },
                size: entry.size.and_then(|n| n.try_into().ok()),
                modified: entry.modified,
                thumbnails: Thumbnails::default(),
                content_hash: None,
                content_hash_algorithm: None,
            });
    }
    Ok(grouped
        .into_iter()
        .map(|(path, items)| ListResult {
            path,
            total: items.len() as i32,
            items,
        })
        .collect())
}
