//! 云端路径解析、目录遍历、复制和移动。
use super::entry::{self, ResolvedEntry};
use super::list::ThumbnailMode;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::listing::PathLookupCache;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::{Entry, EntryRef, Target};
use crate::protocol::{self, is_non_root_file_id};
use crate::utils::remote_path;
use std::collections::{HashMap, HashSet};

pub(super) fn require_directory(entry: Entry, path: &str) -> Result<String, ClientError> {
    if !entry.is_folder() {
        return Err(ClientError::RemoteNotDirectory {
            path: path.to_owned(),
        });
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
            return Err(ClientError::RemoteNotDirectory {
                path: path.to_owned(),
            });
        }
        if last && !parents {
            return Err(ClientError::DirectoryExists {
                path: path.to_owned(),
            });
        }
        (item, false)
    } else {
        if !parents && !last {
            return Err(ClientError::FileNotFound.context(format!("远程父目录 {path}")));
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
        .ok_or(ClientError::InvalidFilePath)?;
    Ok(EnsuredDirectory { id, created })
}

/// 仅两个普通文件之间的同名冲突可通过允许冲突来继续。
pub(super) fn check_conflict(
    parent: &str,
    name: &str,
    source_is_dir: bool,
    existing_is_dir: bool,
    allow_file_conflict: bool,
) -> Result<(), ClientError> {
    if source_is_dir || existing_is_dir {
        return Err(ClientError::DirectoryConflict {
            path: remote_path::cloud_child_path(parent, name),
            existing_is_dir,
        });
    }
    if !allow_file_conflict {
        let path = remote_path::cloud_child_path(parent, name);
        return Err(ClientError::ForceRequired.context(format!("远程目标文件 {path}")));
    }
    Ok(())
}

async fn children_by_id(listing: &PersonalClient<'_>, id: &str) -> Result<Vec<Entry>, ClientError> {
    listing
        .list_files(id)
        .await?
        .into_iter()
        .map(|item| entry::map_entry(item, ThumbnailMode::None))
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
        for entry in children_by_id(listing, &id).await? {
            let name = &entry.name;
            remote_path::validate_name(name)?;
            if !names.insert(name.clone()) {
                return Err(crate::error::invalid("服务端返回重复名称"));
            }
            let child = format!("{}/{name}", path.trim_end_matches('/'));
            if entry.is_folder() {
                pending.push((child.clone(), entry.id.clone(), depth + 1));
            }
            entries.push(ResolvedEntry { path: child, entry });
            if entries.len() > 100_000 {
                return Err(crate::error::invalid("目录条目超过安全上限 100000"));
            }
        }
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

fn check_destination(source: &str, target: &str) -> Result<(), ClientError> {
    if target == source || target.starts_with(&format!("{source}/")) {
        return Err(crate::error::invalid(format!(
            "不能将远程源路径 {source} 复制或移动到自身或子目录 {target}"
        )));
    }
    Ok(())
}

// 反查后按路径复核，避免同名替换将操作重定向到另一个条目。
fn check_id(expected: Option<&str>, actual: &str) -> Result<(), ClientError> {
    if expected.is_some_and(|id| id != actual) {
        return Err(crate::error::invalid("云端条目标识已变更"));
    }
    Ok(())
}

/// 向云端提交批量复制或移动任务。`moving` 为 `true` 时移动，否则复制。
///
/// `force` 允许在源和目标的同名条目都是文件时提交任务，涉及目录的同名冲突会报错。
/// 所有源条目均由云端确认完成后才返回成功。
pub(crate) async fn transfer(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    sources: &[EntryRef<'_>],
    target: EntryRef<'_>,
    force: bool,
    moving: bool,
) -> Result<(), ClientError> {
    if sources.is_empty() {
        return Err(ClientError::NoSourceFiles);
    }
    let target = Target::new(target)?;
    let sources = sources
        .iter()
        .copied()
        .map(Target::non_root)
        .collect::<Result<Vec<_>, _>>()?;
    if let Target::Path(dest) = &target {
        for source in &sources {
            if let Target::Path(path) = source {
                check_destination(path, dest)?;
            }
        }
    }
    let listing = PersonalClient::connect(config, client, ListingRetry::None).await?;
    let wanted = sources
        .iter()
        .chain([&target])
        .filter_map(|t| match t {
            Target::Id(id) => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let located = listing.locate_ids(wanted).await?;
    let path_for = |t: Target| -> Result<(String, Option<String>), ClientError> {
        match t {
            Target::Path(path) => Ok((path, None)),
            Target::Id(id) => Ok((
                located
                    .get(&id)
                    .ok_or(ClientError::FileNotFound)?
                    .path
                    .clone(),
                Some(id),
            )),
        }
    };
    let (target, expected_target) = path_for(target)?;
    let sources = sources
        .into_iter()
        .map(path_for)
        .collect::<Result<Vec<_>, _>>()?;
    let mut cache = PathLookupCache::default();
    let mut paths = cache.lookup(&listing);
    let target_entry = paths
        .resolve_path(&target)
        .await
        .map_err(|err| err.with_remote_path("远程目标目录", &target))?;
    let target_id = require_directory(entry::resolved(target_entry)?, &target)?;
    check_id(expected_target.as_deref(), &target_id)?;
    let mut names = HashMap::new();
    let mut ids = Vec::new();
    for (source, expected) in &sources {
        check_destination(source, &target)?;
        let item = paths
            .resolve_path(source)
            .await
            .map_err(|err| err.with_remote_path("远程源路径", source))?;
        let entry = entry::resolved(item)?;
        check_id(expected.as_deref(), &entry.id)?;
        let (parent, name) = source
            .rsplit_once('/')
            .ok_or(ClientError::InvalidSourcePath)?;
        if let Some(first) = names.insert(name, source) {
            return Err(crate::error::invalid(format!(
                "多个源条目同名  ·  {first} 和 {source}"
            )));
        }
        if target_id == entry.id {
            return Err(crate::error::invalid("目标是源目录自身"));
        }
        let parent = if parent.is_empty() { "/" } else { parent };
        if moving && parent == target {
            return Err(crate::error::invalid(format!(
                "远程源路径 {source} 已在目标目录 {target} 中"
            )));
        }
        if let Some(conflict) = paths
            .find_child(&target_id, name)
            .await
            .map_err(|err| err.with_remote_path("远程目标目录", &target))?
        {
            check_conflict(
                &target,
                name,
                entry.is_folder(),
                conflict.is_folder(),
                force,
            )?;
        }
        ids.push(entry.id);
    }
    if moving {
        listing.move_files(&ids, &target_id).await?;
    } else {
        listing.copy_files(&ids, &target_id).await?;
    }
    crate::success!("{}完成", if moving { "移动" } else { "复制" });

    Ok(())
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
