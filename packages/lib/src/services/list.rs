//! 云端目录的分页列表和递归列表。

use super::entry;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::listing::{DirectoryCursor, ListPageOptions};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::{Entry, ListOrder, Target, ThumbnailMode, check_id};
use crate::{debug, protocol};

const DEFAULT_PAGE_SIZE: i32 = 100;

/// 单个云端目录的列表结果。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ListResult {
    /// 规范化后的云端目录路径。直接按非根目录 ID 列出时为 None。
    pub path: Option<String>,
    /// 该目录直属条目的总数。
    pub total: i32,
    /// 当前页后还有可读取的条目。
    pub has_more: bool,
    /// 本次返回的条目。
    pub items: Vec<Entry>,
}

/// 游标返回的一页，不额外扫描目录统计总数。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ListPage {
    /// 规范化目录路径，仅按非根目录 ID 请求时未知。
    pub path: Option<String>,
    /// 是否还有下一页，空页也可能有后续页。
    pub has_more: bool,
    /// 本页条目。
    pub items: Vec<Entry>,
}

impl IntoIterator for ListResult {
    type Item = Entry;
    type IntoIter = std::vec::IntoIter<Entry>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

/// 列表分页参数，默认返回第一页的至多 100 条。
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct ListOptions {
    /// 云端排序方式，默认按修改时间降序。
    pub order: ListOrder,
    /// 从 `1` 开始的页码。
    pub page: i32,
    /// 每页条目数，必须大于 `0`。
    pub page_size: i32,
    /// 默认不请求缩略图。
    pub thumbnails: ThumbnailMode,
}

impl ListOptions {
    /// 指定目录排序方式。
    #[must_use]
    pub fn with_order(mut self, order: ListOrder) -> Self {
        self.order = order;
        self
    }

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
            order: ListOrder::default(),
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
    /// 各页使用的云端排序方式，默认按修改时间降序。
    pub order: ListOrder,
    /// 各页使用的缩略图规格。
    pub thumbnails: ThumbnailMode,
}

impl Default for ListPagesOptions {
    fn default() -> Self {
        Self {
            order: ListOrder::default(),
            page_size: DEFAULT_PAGE_SIZE,
            thumbnails: ThumbnailMode::default(),
        }
    }
}

impl ListPagesOptions {
    /// 指定目录排序方式。更换排序时需从第一页重新读取。
    #[must_use]
    pub fn with_order(mut self, order: ListOrder) -> Self {
        self.order = order;
        self
    }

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

/// 按服务端游标顺序读取直属条目。丢弃此对象可停止翻页。
pub struct ListPages<'a> {
    listing: PersonalClient<'a>,
    parent: String,
    path: Option<String>,
    cursor: DirectoryCursor,
    options: ListPageOptions,
    mode: ThumbnailMode,
}

impl<'a> ListPages<'a> {
    pub(crate) async fn new(
        config: PersonalConfig<&'a Config>,
        client: &'a HttpClientWrapper,
        target: &Target,
        options: ListPagesOptions,
    ) -> Result<Self, ClientError> {
        let ListPagesOptions {
            page_size: size,
            thumbnails: mode,
            order,
        } = options;
        if size < 1 {
            return Err(ClientError::InvalidPagination);
        }
        let listing = PersonalClient::connect(config, client, ListingRetry::None).await?;
        let parent = match target {
            Target::Path(path) => super::directory::directory_with_listing(&listing, path).await?,
            Target::Id(id) => id.clone(),
            Target::Located { path, id } => {
                let parent = super::directory::directory_with_listing(&listing, path).await?;
                check_id(Some(id), &parent)?;
                parent
            }
        };
        let thumbnails = match mode {
            ThumbnailMode::None => None,
            ThumbnailMode::Standard => Some(protocol::STANDARD_THUMBNAILS),
            ThumbnailMode::WithOriginal => Some(protocol::THUMBNAILS_WITH_ORIGINAL),
        };
        Ok(Self {
            listing,
            parent,
            path: match target {
                Target::Path(path) | Target::Located { path, .. } => Some(path.clone()),
                Target::Id(id) if id == protocol::ROOT_FILE_ID => Some("/".into()),
                Target::Id(_) => None,
            },
            cursor: DirectoryCursor::default(),
            options: ListPageOptions {
                size,
                thumbnails,
                order,
            },
            mode,
        })
    }

    /// 最多发起一次分页请求。空页仍可能有后续页，失败后可重试原页。
    pub async fn next_page(&mut self) -> Result<Option<Vec<Entry>>, ClientError> {
        Ok(self.next_page_with_info().await?.map(|page| page.items))
    }

    /// 与 [Self::next_page] 共用游标，另返回目录路径及是否还有下一页。失败或取消不推进。
    pub async fn next_page_with_info(&mut self) -> Result<Option<ListPage>, ClientError> {
        let page = self
            .cursor
            .next_mapped(&self.listing, &self.parent, self.options, |items| {
                items
                    .into_iter()
                    .map(|item| {
                        let mut entry = entry::map_entry(item, self.mode)?;
                        if let Some(parent) = &self.path {
                            crate::utils::remote_path::validate_name(&entry.name)?;
                            entry.path = Some(crate::utils::remote_path::cloud_child_path(
                                parent,
                                &entry.name,
                            ));
                        }
                        Ok(entry)
                    })
                    .collect()
            })
            .await?;
        Ok(page.map(|(items, has_more)| ListPage {
            path: self.path.clone(),
            items,
            has_more,
        }))
    }
}

pub(crate) async fn list_personal(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    target: Target,
    args: ListOptions,
) -> Result<ListResult, ClientError> {
    args.validate()?;

    let mut pages = ListPages::new(
        config,
        client,
        &target,
        ListPagesOptions::default()
            .with_order(args.order)
            .with_page_size(args.page_size)
            .with_thumbnails(args.thumbnails),
    )
    .await?;
    let page_size = args.page_size as usize;
    let start = (args.page as usize - 1).saturating_mul(page_size);
    let mut total: usize = 0;
    let mut items = Vec::new();
    while let Some(page) = pages.next_page_with_info().await? {
        let offset = start.saturating_sub(total);
        total += page.items.len();
        items.extend(
            page.items
                .into_iter()
                .skip(offset)
                .take(page_size - items.len()),
        );
    }
    debug!("云端目录列表读取完成 count={} total={}", items.len(), total);
    Ok(ListResult {
        path: match target {
            Target::Path(path) | Target::Located { path, .. } => Some(path),
            Target::Id(_) => None,
        },
        has_more: start.saturating_add(items.len()) < total,
        total: i32::try_from(total).map_err(|_| ClientError::Api("目录条目数超过范围".into()))?,
        items,
    })
}

pub(crate) async fn list_recursive(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    target: Target,
) -> Result<Vec<ListResult>, ClientError> {
    use super::directory as dirs;
    let listing = PersonalClient::connect(config, client, ListingRetry::None).await?;
    let entry::ResolvedEntry { path: root, entry } = entry::resolve_entry(&listing, target).await?;
    let id = dirs::require_directory(entry, &root)?;
    let entries = dirs::tree_with_listing(&listing, root.clone(), id).await?;
    let mut grouped = std::collections::BTreeMap::<String, Vec<Entry>>::new();
    grouped.insert(root, vec![]);
    for entry::ResolvedEntry { path, entry } in entries {
        let (parent, _) = path.rsplit_once('/').ok_or(ClientError::InvalidFilePath)?;
        if entry.is_folder() {
            grouped.entry(path.clone()).or_default();
        }
        grouped
            .entry(if parent.is_empty() {
                "/".into()
            } else {
                parent.into()
            })
            .or_default()
            .push(entry);
    }
    Ok(grouped
        .into_iter()
        .map(|(path, items)| ListResult {
            path: Some(path),
            total: items.len() as i32,
            has_more: false,
            items,
        })
        .collect())
}
