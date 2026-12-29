//! 云端目录的分页列表和递归列表。

use super::entry;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::listing::{DirectoryCursor, ListMode, ListPageOptions};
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
            return Err(ClientError::new(
                crate::ClientErrorDetail::InvalidPagination,
            ));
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
    /// 仅请求直属文件夹，默认同时返回文件和文件夹。
    pub folders_only: bool,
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
            folders_only: false,
            page_size: DEFAULT_PAGE_SIZE,
            thumbnails: ThumbnailMode::default(),
        }
    }
}

impl ListPagesOptions {
    /// 在云端分页前限定为直属文件夹。
    #[must_use]
    pub fn with_folders_only(mut self, folders_only: bool) -> Self {
        self.folders_only = folders_only;
        self
    }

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
            folders_only,
            page_size: size,
            thumbnails: mode,
            order,
        } = options;
        if size < 1 {
            return Err(ClientError::new(
                crate::ClientErrorDetail::InvalidPagination,
            ));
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
                mode: ListMode::Children,
                folders_only,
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
                    .map(|item| Entry::from_personal(item, self.mode, self.path.as_deref()))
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

// 写入后搜索结果与总数可能短暂不同步。固定已解析的目录 ID，每轮从头读取，
// 只对尚未交付给调用方的完整查询重试，不能在流式游标中重放已经交付的页。
async fn consistent_listing<T>(
    mut read: impl AsyncFnMut() -> Result<T, ClientError>,
) -> Result<T, ClientError> {
    let mut delays = [300, 800, 2000].into_iter();
    let mut retries = 0;
    loop {
        let error = match read().await {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        if matches!(
            error.detail(),
            crate::ClientErrorDetail::InconsistentDirectoryTotal
        ) && let Some(ms) = delays.next()
        {
            retries += 1;
            debug!("重新读取目录 retry={retries} delay_ms={ms}");
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        } else {
            return Err(error.retried(retries));
        }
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
    pages.options.mode = ListMode::Counted;
    consistent_listing(async || {
        pages.cursor = DirectoryCursor::default();
        counted_page(&mut pages, args).await
    })
    .await
}

async fn counted_page(
    pages: &mut ListPages<'_>,
    args: ListOptions,
) -> Result<ListResult, ClientError> {
    let page_size = args.page_size as usize;
    let start = (args.page as usize - 1).saturating_mul(page_size);
    // 页码是逻辑分页。云端可能返回短页或空页，收齐目标页后无需继续统计。
    let mut items = Vec::new();
    let mut received = 0usize;
    while let Some(page) = pages.next_page_with_info().await? {
        let offset = start.saturating_sub(received);
        received += page.items.len();
        items.extend(
            page.items
                .into_iter()
                .skip(offset)
                .take(page_size - items.len()),
        );
        if items.len() == page_size || start >= pages.cursor.total()? || !page.has_more {
            break;
        }
    }
    let total = pages.cursor.total()?;
    debug!("云端目录列表读取完成 count={} total={}", items.len(), total);
    Ok(ListResult {
        path: pages.path.take(),
        has_more: start.saturating_add(items.len()) < total,
        total: i32::try_from(total).map_err(|_| ClientError::api("目录条目数超过范围".into()))?,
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
    consistent_listing(async || recursive_tree(&listing, &id).await)
        .await?
        .group(root, id)
}

async fn recursive_tree(
    listing: &PersonalClient<'_>,
    id: &str,
) -> Result<DirectoryTree, ClientError> {
    let mut cursor = DirectoryCursor::default();
    let options = ListPageOptions {
        mode: ListMode::Recursive,
        ..Default::default()
    };
    let mut tree = DirectoryTree::default();
    while let Some(items) = cursor.next_page(listing, id, options).await? {
        if cursor.total()? > 100_000 {
            return Err(crate::error::invalid("目录条目超过安全上限 100000"));
        }
        for mut item in items {
            let parent = item
                .parent_id
                .take()
                .ok_or_else(|| ClientError::api("递归列表缺少父目录标识".into()))?;
            let entry = Entry::from_personal(item, ThumbnailMode::None, None)?;
            crate::utils::remote_path::validate_name(&entry.name)?;
            if entry.id == id || !tree.ids.insert(entry.id.clone()) {
                return Err(crate::error::invalid("目录循环或重复条目标识"));
            }
            tree.children.entry(parent).or_default().push(entry);
        }
    }
    Ok(tree)
}

/// 父目录可能比子项晚到，收齐后只从指定根开始重建，拒绝任何无法归属的条目。
#[derive(Default)]
struct DirectoryTree {
    children: std::collections::HashMap<String, Vec<Entry>>,
    ids: std::collections::HashSet<String>,
}

impl DirectoryTree {
    fn group(mut self, root: String, id: String) -> Result<Vec<ListResult>, ClientError> {
        let mut pending = vec![(root, id, 0usize)];
        let mut groups = Vec::new();
        while let Some((path, id, depth)) = pending.pop() {
            if depth > 256 {
                return Err(crate::error::invalid("目录层级过深"));
            }
            let mut items = self.children.remove(&id).unwrap_or_default();
            items.sort_unstable_by(|a, b| a.name.cmp(&b.name));
            if items.windows(2).any(|pair| pair[0].name == pair[1].name) {
                return Err(crate::error::invalid("服务端返回重复名称"));
            }
            for item in &mut items {
                let child = crate::utils::remote_path::cloud_child_path(&path, &item.name);
                if item.is_folder() {
                    pending.push((child.clone(), item.id.clone(), depth + 1));
                }
                item.path = Some(child);
            }
            groups.push(ListResult {
                path: Some(path),
                total: items.len() as i32,
                has_more: false,
                items,
            });
        }
        if !self.children.is_empty() {
            return Err(crate::error::invalid("目录循环、父目录缺失或条目超出范围"));
        }
        groups.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok(groups)
    }
}
