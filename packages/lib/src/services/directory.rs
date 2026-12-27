//! 云端目录的解析、创建、复核和遍历。
use super::entry::{self, ResolvedEntry};
use crate::client::api::personal::client::PersonalClient;
use crate::error::ClientError;
use crate::models::entry::{Entry, ThumbnailMode};
use crate::protocol::{self, is_non_root_file_id};
use crate::utils::remote_path;
use std::collections::HashSet;

#[cfg(test)]
use crate::{
    client::{api::personal::client::ListingRetry, http::HttpClientWrapper},
    config::{Config, personal::PersonalConfig},
};

pub(super) fn require_directory(entry: Entry, path: &str) -> Result<String, ClientError> {
    if !entry.is_folder() {
        return Err(ClientError::new(
            crate::ClientErrorDetail::RemoteNotDirectory {
                path: path.to_owned(),
            },
        ));
    }
    Ok(entry.id)
}

pub(super) async fn directory_with_listing(
    listing: &PersonalClient<'_>,
    path: &str,
) -> Result<String, ClientError> {
    let entry = entry::resolve_path(listing, path).await?;
    require_directory(entry, path)
}

pub(super) async fn confirm_directory(
    listing: &PersonalClient<'_>,
    path: &str,
    expected_id: &str,
) -> anyhow::Result<()> {
    use anyhow::Context;
    let current = directory_with_listing(listing, path)
        .await
        .with_context(|| format!("无法复核云端目录 {path}"))?;
    anyhow::ensure!(current == expected_id, "云端目录 {path} 的 ID 已变更");
    Ok(())
}

pub(super) struct EnsuredDirectory {
    pub(super) id: String,
    pub(super) created: bool,
}

pub(super) async fn ensure_personal_dir(
    listing: &PersonalClient<'_>,
    path: &str,
    parents: bool,
) -> Result<(EnsuredDirectory, HashSet<String>), ClientError> {
    let mut directory = EnsuredDirectory {
        id: protocol::ROOT_FILE_ID.to_owned(),
        created: false,
    };
    let mut parts = remote_path::components(path).peekable();
    let mut current = String::new();
    let mut seen_ids = HashSet::from([directory.id.clone()]);
    while let Some(name) = parts.next() {
        let last = parts.peek().is_none();
        current.push('/');
        current.push_str(name);
        directory =
            ensure_personal_child_dir(listing, &directory.id, &current, parents, last).await?;
        if !seen_ids.insert(directory.id.clone()) {
            return Err(crate::error::invalid("路径解析返回根目录别名或目录循环"));
        }
    }
    Ok((directory, seen_ids))
}

pub(super) async fn ensure_personal_child_dir(
    listing: &PersonalClient<'_>,
    parent_id: &str,
    path: &str,
    parents: bool,
    last: bool,
) -> Result<EnsuredDirectory, ClientError> {
    let name = path.rsplit('/').next().unwrap_or_default();
    let (item, created) = if let Some(item) = listing.find_child(parent_id, name).await? {
        if !item.is_folder() {
            return Err(ClientError::new(
                crate::ClientErrorDetail::RemoteNotDirectory {
                    path: path.to_owned(),
                },
            ));
        }
        if last && !parents {
            return Err(ClientError::new(
                crate::ClientErrorDetail::DirectoryExists {
                    path: path.to_owned(),
                },
            ));
        }
        (item, false)
    } else {
        if !parents && !last {
            return Err(ClientError::new(crate::ClientErrorDetail::FileNotFound)
                .context(format!("远程父目录 {path}")));
        }
        listing.create_directory(parent_id, name).await?;
        // 重新解析实际目录，防止后续操作误用自动改名后创建的同级目录。
        let item = listing
            .find_child(parent_id, name)
            .await?
            .ok_or_else(|| crate::error::invalid("创建后无法确认目录名称"))?;
        if !item.is_folder() {
            return Err(crate::error::invalid("创建后目录类型冲突"));
        }
        (item, true)
    };
    let id = item
        .file_id
        .filter(|id| is_non_root_file_id(id))
        .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
    Ok(EnsuredDirectory { id, created })
}

async fn children_by_id(listing: &PersonalClient<'_>, id: &str) -> Result<Vec<Entry>, ClientError> {
    listing
        .list_files(id)
        .await?
        .into_iter()
        .map(|item| Entry::from_personal(item, ThumbnailMode::None, None))
        .collect()
}

pub(super) async fn tree_with_listing(
    listing: &PersonalClient<'_>,
    root: String,
    root_id: String,
) -> Result<Vec<ResolvedEntry>, ClientError> {
    let mut pending = vec![(root, root_id, 0usize)];
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    while let Some((path, id, depth)) = pending.pop() {
        if depth > 256 || !seen.insert(id.clone()) {
            return Err(crate::error::invalid("目录循环或层级过深"));
        }
        let mut names = HashSet::new();
        for mut entry in children_by_id(listing, &id).await? {
            let name = &entry.name;
            remote_path::validate_name(name)?;
            if !names.insert(name.clone()) {
                return Err(crate::error::invalid("服务端返回重复名称"));
            }
            let child = format!("{}/{name}", path.trim_end_matches('/'));
            if entry.is_folder() {
                pending.push((child.clone(), entry.id.clone(), depth + 1));
            }
            entry.path = Some(child.clone());
            entries.push(ResolvedEntry { path: child, entry });
            if entries.len() > 100_000 {
                return Err(crate::error::invalid("目录条目超过安全上限 100000"));
            }
        }
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

/// 按云端路径查找文件或目录。根路径 `/` 返回目录条目，其 ID 为 `/`。
#[cfg(test)]
pub(crate) async fn resolve_entry_for_test(
    config: &Config,
    path: &str,
) -> Result<Entry, ClientError> {
    let config = PersonalConfig::new(config)?;
    let path = remote_path::normalize(path)?;
    if path == "/" {
        return Ok(entry::root());
    }
    let client = HttpClientWrapper::new()?;
    let listing = PersonalClient::connect(config, &client, ListingRetry::None).await?;
    entry::resolve_path(&listing, &path).await
}

/// 按云端路径查找目录 ID。路径指向文件时返回错误。
#[cfg(test)]
pub(crate) async fn resolve_directory_for_test(
    config: &Config,
    path: &str,
) -> Result<String, ClientError> {
    require_directory(resolve_entry_for_test(config, path).await?, path)
}

/// 返回直属子条目。
#[cfg(test)]
pub(crate) async fn list_children_for_test(
    config: &Config,
    path: &str,
) -> Result<Vec<Entry>, ClientError> {
    let config = PersonalConfig::new(config)?;
    let path = remote_path::normalize(path)?;
    let client = HttpClientWrapper::new()?;
    let listing = PersonalClient::connect(config, &client, ListingRetry::None).await?;
    let id = directory_with_listing(&listing, &path).await?;
    children_by_id(&listing, &id).await
}

/// 递归列出 `root` 的所有后代，按完整云端路径排序。
#[cfg(test)]
pub(crate) async fn list_tree_for_test(
    config: &Config,
    root: &str,
) -> Result<Vec<ResolvedEntry>, ClientError> {
    let config = PersonalConfig::new(config)?;
    let client = HttpClientWrapper::new()?;
    let listing = PersonalClient::connect(config, &client, ListingRetry::None).await?;
    let root = remote_path::normalize(root)?;
    let id = directory_with_listing(&listing, &root).await?;
    tree_with_listing(&listing, root, id).await
}
