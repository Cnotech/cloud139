use super::client::{ListingRetry, PersonalClient};
use crate::client::api::response::require_success;
use crate::error::{ClientError, invalid};
use crate::models::entry::ListOrder;
use crate::models::list::{PersonalEntry, PersonalListData, PersonalListResp};
use crate::protocol;
use crate::utils::retry::RetryError;
use futures_util::{Stream, TryStreamExt};
use std::{
    collections::{HashMap, HashSet},
    pin::pin,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListMode {
    Children,
    Counted,
    Recursive,
}

#[derive(Clone, Copy)]
pub(crate) struct ListPageOptions {
    pub size: i32,
    pub folders_only: bool,
    pub order: ListOrder,
    pub mode: ListMode,
    pub thumbnails: Option<&'static [&'static str]>,
}

impl Default for ListPageOptions {
    fn default() -> Self {
        Self {
            size: 100,
            folders_only: false,
            mode: ListMode::Children,
            order: ListOrder::default(),
            thumbnails: None,
        }
    }
}

pub(crate) struct DirectoryCursor {
    next: Option<String>,
    seen: HashSet<String>,
    total: Option<usize>,
    received: usize,
}

impl Default for DirectoryCursor {
    fn default() -> Self {
        Self {
            next: Some(String::new()),
            seen: HashSet::new(),
            total: None,
            received: 0,
        }
    }
}

impl DirectoryCursor {
    pub(crate) fn total(&self) -> Result<usize, ClientError> {
        self.total
            .ok_or_else(|| ClientError::api("云端未返回目录条目总数".into()))
    }

    pub(crate) async fn next_page(
        &mut self,
        client: &PersonalClient<'_>,
        parent_id: &str,
        options: ListPageOptions,
    ) -> Result<Option<Vec<PersonalEntry>>, ClientError> {
        self.next_mapped(client, parent_id, options, Ok)
            .await
            .map(|page| page.map(|(items, _)| items))
    }

    pub(crate) async fn next_mapped<T>(
        &mut self,
        client: &PersonalClient<'_>,
        parent_id: &str,
        options: ListPageOptions,
        map: impl FnOnce(Vec<PersonalEntry>) -> Result<T, ClientError> + Send,
    ) -> Result<Option<(T, bool)>, ClientError> {
        let Some(cursor) = self.next.as_deref() else {
            return Ok(None);
        };
        let page = client.page(parent_id, cursor, options).await?;
        let next = page.next_page_cursor.filter(|next| !next.is_empty());
        if next
            .as_ref()
            .is_some_and(|next| next == cursor || self.seen.contains(next))
        {
            return Err(ClientError::new(crate::ClientErrorDetail::Api(
                "分页游标重复，已停止列目录".into(),
            )));
        }
        let received = self.received + page.items.len();
        if options.mode != ListMode::Children {
            let total = page
                .total
                .ok_or_else(|| ClientError::api("云端未返回目录条目总数".into()))?;
            if self.total.is_some_and(|previous| total != previous)
                || received > total
                || (next.is_none() && received != total)
            {
                crate::debug!(
                    "目录分页计数不一致 previous_total={:?} total={total} received={received} has_more={}",
                    self.total,
                    next.is_some()
                );
                return Err(ClientError::new(
                    crate::ClientErrorDetail::InconsistentDirectoryTotal,
                ));
            }
        }
        let items = map(page.items)?;
        self.total = page.total;
        self.received = received;
        // 解析与条目映射成功后才推进，取消或可重试失败保留原游标。
        self.seen.insert(cursor.to_owned());
        let has_more = next.is_some();
        self.next = next;
        Ok(Some((items, has_more)))
    }
}

#[derive(Default)]
struct ListedChildren {
    cursor: DirectoryCursor,
    by_name: HashMap<String, PersonalEntry>,
}

/// 可跨多次调用复用的目录分页缓存。
#[derive(Default)]
pub(crate) struct PathLookupCache {
    directories: HashMap<String, ListedChildren>,
}

impl PathLookupCache {
    pub(crate) fn lookup<'a, 'config>(
        &'a mut self,
        client: &'a PersonalClient<'config>,
    ) -> PathLookup<'a, 'config> {
        PathLookup {
            client,
            directories: &mut self.directories,
        }
    }
}

/// 在一批只读预检中复用已经读取的目录分页。
pub(crate) struct PathLookup<'a, 'config> {
    client: &'a PersonalClient<'config>,
    directories: &'a mut HashMap<String, ListedChildren>,
}

impl<'a, 'config> PathLookup<'a, 'config> {
    pub(crate) async fn resolve_path(
        &mut self,
        path: &str,
    ) -> Result<Option<PersonalEntry>, ClientError> {
        resolve_path_with(path, Lookup::Cached(self)).await
    }

    pub(crate) async fn find_child(
        &mut self,
        parent: &str,
        name: &str,
    ) -> Result<Option<PersonalEntry>, ClientError> {
        let directory = self.directories.entry(parent.to_owned()).or_default();
        loop {
            if let Some(item) = directory.by_name.get(name) {
                return Ok(Some(item.clone()));
            }
            let Some(items) = directory
                .cursor
                .next_page(self.client, parent, ListPageOptions::default())
                .await?
            else {
                return Ok(None);
            };
            for item in items {
                if let Some(name) = &item.name {
                    directory.by_name.entry(name.clone()).or_insert(item);
                }
            }
        }
    }
}

// 显式表示查找方式，使跨 await 的状态可在线程间发送。
enum Lookup<'a, 'b, 'c> {
    Direct(&'a PersonalClient<'c>),
    Cached(&'a mut PathLookup<'b, 'c>),
    Rename(
        &'a PersonalClient<'c>,
        &'a str,
        &'a mut String,
        &'a mut Option<PersonalEntry>,
    ),
    Destination(&'a PersonalClient<'c>, &'a mut Option<String>),
}

async fn resolve_path_with(
    path: &str,
    mut lookup: Lookup<'_, '_, '_>,
) -> Result<Option<PersonalEntry>, ClientError> {
    if path.split('/').count() > 258 {
        return Err(invalid("目录层级过深"));
    }
    let mut current: Option<PersonalEntry> = None;
    let mut seen = HashSet::from([protocol::ROOT_FILE_ID.to_owned()]);
    let mut parts = crate::utils::remote_path::components(path)
        .enumerate()
        .peekable();
    while let Some((depth, part)) = parts.next() {
        let parent = match &current {
            Some(item) if item.is_folder() => item
                .file_id
                .as_deref()
                .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?,
            Some(_) => {
                let parent = crate::utils::remote_path::components(path)
                    .take(depth)
                    .collect::<Vec<_>>()
                    .join("/");
                return Err(ClientError::new(
                    crate::ClientErrorDetail::RemoteNotDirectory {
                        path: format!("/{parent}"),
                    },
                ));
            }
            None => protocol::ROOT_FILE_ID,
        };
        let item = match &mut lookup {
            Lookup::Cached(cache) => cache.find_child(parent, part).await?,
            Lookup::Rename(client, target, parent_id, conflict) if parts.peek().is_none() => {
                **parent_id = parent.to_owned();
                let mut source = None;
                let mut pages = pin!(client.pages(parent, ListPageOptions::default()));
                while let Some(items) = pages.try_next().await? {
                    for item in items {
                        let slot = match item.name.as_deref() {
                            Some(name) if name == part => &mut source,
                            Some(name) if name == *target => &mut **conflict,
                            _ => continue,
                        };
                        if slot.replace(item).is_some() {
                            return Err(ClientError::entry_changed("改名时无法唯一定位同名条目"));
                        }
                    }
                }
                source
            }
            Lookup::Destination(client, parent_id) if parts.peek().is_none() => {
                **parent_id = Some(parent.to_owned());
                let child = client.find_child(parent, part).await?;
                // 仅允许目标的最后一级缺失。已有条目仍须经过下方的 ID 和循环检查。
                if child.is_none() {
                    return Ok(None);
                }
                child
            }
            Lookup::Direct(client)
            | Lookup::Rename(client, ..)
            | Lookup::Destination(client, _) => client.find_child(parent, part).await?,
        }
        .ok_or(ClientError::new(crate::ClientErrorDetail::FileNotFound))?;
        let id = item
            .file_id
            .as_ref()
            .filter(|id| id.as_str() == protocol::ROOT_FILE_ID || protocol::is_non_root_file_id(id))
            .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
        if !seen.insert(id.clone()) {
            return Err(invalid("路径解析返回根目录别名或目录循环"));
        }
        current = Some(item);
    }
    Ok(current)
}

impl PersonalClient<'_> {
    /// 一次遍历解析非根目标，返回已有父目录的 ID 和可选的目标条目。
    pub(crate) async fn resolve_destination(
        &self,
        path: &str,
    ) -> Result<(String, Option<PersonalEntry>), ClientError> {
        let mut parent = None;
        let item = resolve_path_with(path, Lookup::Destination(self, &mut parent)).await?;
        Ok((
            parent.ok_or(ClientError::new(
                crate::ClientErrorDetail::CannotOperateOnRoot,
            ))?,
            item,
        ))
    }

    /// 解析规范化后的路径。根目录没有对应的列表条目。
    pub(crate) async fn resolve_path(
        &self,
        path: &str,
    ) -> Result<Option<PersonalEntry>, ClientError> {
        resolve_path_with(path, Lookup::Direct(self)).await
    }

    /// 流式检查同级冲突，只保留源和目标名称对应的条目。
    pub(crate) async fn resolve_rename(
        &self,
        path: &str,
        target: &str,
    ) -> Result<(String, PersonalEntry, Option<PersonalEntry>), ClientError> {
        let mut parent = String::new();
        let mut conflict = None;
        let item = resolve_path_with(
            path,
            Lookup::Rename(self, target, &mut parent, &mut conflict),
        )
        .await?
        .ok_or(ClientError::new(
            crate::ClientErrorDetail::CannotOperateOnRoot,
        ))?;
        Ok((parent, item, conflict))
    }

    pub(crate) async fn find_child(
        &self,
        parent_id: &str,
        name: &str,
    ) -> Result<Option<PersonalEntry>, ClientError> {
        let mut pages = pin!(self.pages(parent_id, ListPageOptions::default()));
        while let Some(items) = pages.try_next().await? {
            if let Some(item) = items
                .into_iter()
                .find(|item| item.name.as_deref() == Some(name))
            {
                return Ok(Some(item));
            }
        }
        Ok(None)
    }

    pub(crate) async fn list_files(
        &self,
        parent_id: &str,
    ) -> Result<Vec<PersonalEntry>, ClientError> {
        self.pages(parent_id, ListPageOptions::default())
            .try_fold(Vec::new(), |mut all, items| async {
                all.extend(items);
                Ok(all)
            })
            .await
    }

    pub(crate) fn pages<'b>(
        &'b self,
        parent_id: &'b str,
        options: ListPageOptions,
    ) -> impl Stream<Item = Result<Vec<PersonalEntry>, ClientError>> + 'b {
        futures_util::stream::try_unfold(DirectoryCursor::default(), move |mut cursor| async move {
            let items = cursor.next_page(self, parent_id, options).await?;
            Ok(items.map(|items| (items, cursor)))
        })
    }

    async fn page(
        &self,
        parent_id: &str,
        cursor: &str,
        options: ListPageOptions,
    ) -> Result<PersonalListData, ClientError> {
        let (field, direction) = match options.order {
            ListOrder::NameAsc => ("name", "ASC"),
            ListOrder::NameDesc => ("name", "DESC"),
            ListOrder::ModifiedAsc => ("updated_at", "ASC"),
            ListOrder::ModifiedDesc => ("updated_at", "DESC"),
        };
        let mut body = serde_json::json!({
            "orderBy": field,
            "orderDirection": direction,
            "pageInfo": { "pageCursor": cursor, "pageSize": options.size },
            "parentFileId": parent_id,
        });
        if options.folders_only {
            body["type"] = protocol::FILE_TYPE_FOLDER.into();
        }
        if let Some(styles) = options.thumbnails {
            body["imageThumbnailStyleList"] = serde_json::json!(styles);
        }
        let endpoint = if options.mode != ListMode::Children {
            body["recursive"] = (options.mode == ListMode::Recursive).into();
            body["returnTotalCount"] = true.into();
            protocol::SEARCH_DIRECTORY
        } else {
            protocol::LIST_FILES
        };
        // 分页器推进游标前，先重试当前请求；业务失败判定也在重试范围内
        // （云侧“系统服务调用超时”会以 success=false 返回）。
        let request = || async {
            let response = self.request::<PersonalListResp>(endpoint, &body).await?;
            require_success(response.base, "获取目录列表失败")?;
            response.data.ok_or_else(|| {
                ClientError::new(crate::ClientErrorDetail::Api(
                    "获取目录列表失败: 无数据".into(),
                ))
            })
        };
        match self.retry {
            ListingRetry::None => request().await,
            ListingRetry::Transient {
                retries,
                backoff_secs,
                timeout,
            } => crate::utils::retry::with_retries(retries, backoff_secs, || async {
                if let Some(timeout) = timeout {
                    tokio::time::timeout(timeout, request())
                        .await
                        .map_err(|error| {
                            ClientError::new(crate::ClientErrorDetail::Io(std::io::Error::new(
                                std::io::ErrorKind::TimedOut,
                                error,
                            )))
                        })?
                        .map_err(Into::into)
                } else {
                    request().await.map_err(Into::into)
                }
            })
            .await
            .map_err(|error| {
                // 保留实际重试次数：成功报告要靠它给出 failures[].retries。
                // 没有发生重试时 `with_retries` 不加这个 context，错误按原样返回。
                let attempts = error
                    .downcast_ref::<RetryError>()
                    .map(|error| error.attempts);
                let error = error
                    .downcast::<ClientError>()
                    .unwrap_or_else(ClientError::from_anyhow);
                match attempts {
                    Some(attempts) => error.retried(attempts),
                    None => error,
                }
            }),
        }
    }
}

#[cfg(test)]
use crate::{
    client::http::HttpClientWrapper,
    config::{Config, personal::PersonalConfig},
    debug,
};

#[cfg(test)]
impl HttpClientWrapper {
    pub(crate) async fn check_file_exists_for_test(
        &self,
        config: &Config,
        parent_file_id: &str,
        file_name: &str,
    ) -> Result<bool, ClientError> {
        let config = PersonalConfig::new(config)?;
        debug!(
            "检查云端文件是否存在 parent={} name={}",
            parent_file_id, file_name
        );
        let personal = PersonalClient::connect(config, self, ListingRetry::None).await?;
        let exists = personal
            .find_child(parent_file_id, file_name)
            .await?
            .is_some();
        debug!("已检查云端文件是否存在 result={}", exists);
        Ok(exists)
    }

    pub(crate) async fn list_personal_files_for_test(
        &self,
        config: &Config,
        parent_file_id: &str,
    ) -> Result<Vec<crate::models::list::PersonalEntry>, ClientError> {
        PersonalClient::connect(PersonalConfig::new(config)?, self, ListingRetry::None)
            .await?
            .list_files(parent_file_id)
            .await
    }
}
