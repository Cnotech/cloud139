//! 云端目录的分页列表和递归列表。

use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::listing::ListPageOptions;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::debug;
use crate::error::ClientError;
use crate::models::file_item::{EntryKind, FileItem};
use crate::models::list::{PersonalThumbnail, parse_personal_time};
use crate::protocol;
use crate::utils::remote_path;
use futures_util::TryStreamExt;
use std::pin::pin;

/// 单个云端目录的列表结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListResult {
    /// 规范化后的云端目录路径。
    pub path: String,
    /// 该目录直属条目的总数。
    pub total: i32,
    /// 本次返回的条目。
    pub items: Vec<FileItem>,
}

/// 列表分页参数，默认返回第一页的至多 100 条。
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct ListOptions {
    /// 从 `1` 开始的页码。
    pub page: i32,
    /// 每页条目数，必须大于 `0`。
    pub page_size: i32,
}

impl Default for ListOptions {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 100,
        }
    }
}

pub(crate) async fn list_personal(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    path: &str,
    args: ListOptions,
) -> Result<ListResult, ClientError> {
    if args.page < 1 || args.page_size < 1 {
        return Err(ClientError::InvalidPagination);
    }
    let path = remote_path::normalize(path)?;
    let listing = PersonalClient::connect(config, client, ListingRetry::None).await?;
    let parent = super::directory::directory_with_listing(&listing, &path).await?;
    let thumbnails = if config.use_large_thumbnail {
        protocol::THUMBNAILS_WITH_ORIGINAL
    } else {
        protocol::STANDARD_THUMBNAILS
    };
    let mut pages = pin!(listing.pages(
        &parent,
        ListPageOptions {
            size: args.page_size,
            thumbnails: Some(thumbnails),
        }
    ));
    let page_size = args.page_size as usize;
    let start = (args.page as usize - 1).saturating_mul(page_size);
    let mut total: usize = 0;
    let mut items = Vec::new();
    while let Some(page) = pages.try_next().await? {
        let offset = start.saturating_sub(total);
        total += page.len();
        items.extend(
            page.into_iter()
                .skip(offset)
                .take(page_size - items.len())
                .map(|item| {
                    let kind = if item.is_folder() {
                        EntryKind::Folder
                    } else {
                        EntryKind::File
                    };
                    let modified =
                        parse_personal_time(item.updated_at.as_deref().unwrap_or_default());
                    FileItem {
                        name: item.name.unwrap_or_default(),
                        kind,
                        size: item.size.unwrap_or(0),
                        modified,
                        content_hash: item.content_hash,
                        content_hash_algorithm: item.content_hash_algorithm,
                        thumbnail_url: pick_thumbnail(item.thumbnail_urls),
                    }
                }),
        );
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
    for entry in entries {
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
                name: name.into(),
                kind: if entry.folder {
                    EntryKind::Folder
                } else {
                    EntryKind::File
                },
                size: entry.size.unwrap_or(0),
                modified: entry.modified,
                content_hash: None,
                content_hash_algorithm: None,
                thumbnail_url: None,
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

/// 从 wire 的 `thumbnailUrls` 中选取缩略图直链，优先 `Large`，其次 `Small`，
/// 最后取任意非空地址；没有可用地址时返回 `None`。
fn pick_thumbnail(thumbnails: Option<Vec<PersonalThumbnail>>) -> Option<String> {
    let items = thumbnails?;
    let by_style = |style: &str| {
        items
            .iter()
            .filter(|t| t.style.as_deref() == Some(style))
            .filter_map(|t| t.url.clone())
            .find(|url| !url.is_empty())
    };
    by_style("Large").or_else(|| by_style("Small")).or_else(|| {
        items
            .iter()
            .filter_map(|t| t.url.clone())
            .find(|url| !url.is_empty())
    })
}
