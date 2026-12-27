use super::{LocalUpload, log_uploaded, upload_size, upload_to_parent};
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::{
    ClientError, invalid,
    upload::{UploadFailure, UploadIncomplete},
};
use crate::models::sync_item::{FileEntry, SyncEntryKind};
use crate::progress::{ProgressFactory, complete_progress};
use crate::services::conflict::{ConflictPolicy, check_conflict};
use crate::services::directory as dirs;
use crate::services::local_scan::scan_source;
use crate::utils::path_filter::path_and_ancestors;
use crate::utils::{path::safe_local, remote_path};
use std::collections::{HashMap, hash_map::Entry};
use std::path::Path;

pub(super) async fn upload_personal_tree(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    source: LocalUpload<'_>,
    remote: &str,
    contents_only: bool,
    policy: ConflictPolicy,
    progress: Option<&ProgressFactory<'_>>,
) -> Result<String, ClientError> {
    let remote = remote_path::normalize(remote)?;
    let local = source.path.to_owned();
    let entries = tokio::task::spawn_blocking(move || scan_upload_directory(&local))
        .await
        .map_err(ClientError::background)?
        .map_err(ClientError::from_anyhow)?;
    let root = if contents_only {
        remote
    } else {
        let name = source
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
        remote_path::validate_name(name)?;
        format!("{}/{}", remote.trim_end_matches('/'), name)
    };
    upload_directory_entries(config, client, source, &root, entries, policy, progress).await?;
    Ok(root)
}

fn scan_upload_directory(local: &Path) -> anyhow::Result<Vec<FileEntry>> {
    safe_local(local)?;
    if !local.is_dir() {
        return Err(invalid("递归上传源必须是目录").into());
    }
    let entries = scan_source(local, true, &[])?.items;
    // 修改云端前，先校验完整的本地上传计划。
    for entry in &entries {
        remote_path::validate_relative_path(&entry.rel_path)?;
        safe_local(&local.join(&entry.rel_path))?;
    }
    Ok(entries)
}

async fn upload_directory_entries(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    source: LocalUpload<'_>,
    root: &str,
    entries: Vec<FileEntry>,
    policy: ConflictPolicy,
    progress: Option<&ProgressFactory<'_>>,
) -> Result<(), ClientError> {
    if root == "/" && entries.is_empty() {
        return Ok(());
    }
    let listing = PersonalClient::connect(config, client, ListingRetry::DIRECTORY).await?;
    let (root_dir, root_ancestors) = dirs::ensure_personal_dir(&listing, root, true).await?;
    let mut directories = HashMap::from([("", root_dir.id)]);
    let mut names_by_parent = HashMap::<String, HashMap<String, bool>>::new();
    let mut uploaded = 0;
    let mut failures = Vec::new();
    let files = entries.iter().filter(|e| e.kind == SyncEntryKind::File);
    let count = files.clone().count();
    let total = files.map(|e| e.size).try_fold(0u64, u64::checked_add);
    for entry in &entries {
        let (parent, name) = remote_path::split_relative(&entry.rel_path);
        let parent_id = directories
            .get(parent)
            .ok_or_else(|| invalid("上传计划缺少父目录"))?;
        if entry.kind == SyncEntryKind::Directory {
            // 本地扫描按相对路径排序，父目录在子条目之前处理。
            let remote = remote_path::cloud_child_path(root, &entry.rel_path);
            let id = dirs::ensure_personal_child_dir(&listing, parent_id, &remote, true, false)
                .await
                .and_then(|dir| {
                    let id = dir.id;
                    if root_ancestors.contains(&id)
                        || path_and_ancestors(parent)
                            .filter_map(|ancestor| directories.get(ancestor))
                            .any(|ancestor_id| ancestor_id == &id)
                    {
                        return Err(invalid("路径解析返回根目录别名或目录循环"));
                    }
                    Ok(id)
                })
                .map_err(|error| {
                    error.context(format!(
                        "创建目录 {} 失败；此前条目可能已完成",
                        entry.rel_path
                    ))
                })?;
            if let Some(names) = names_by_parent.get_mut(parent_id) {
                names.insert(name.to_owned(), true);
            }
            directories.insert(&entry.rel_path, id);
            continue;
        }
        let path = source.path.join(&entry.rel_path);
        let size = upload_size(&path).await;
        let pb = size
            .as_ref()
            .ok()
            .and_then(|&size| progress?(&entry.rel_path, size as u64));
        if let Some(pb) = &pb {
            pb.set_batch(count, total);
        }
        let result = async {
            let size = size?;
            let names = match names_by_parent.entry(parent_id.clone()) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let mut names = HashMap::<String, bool>::new();
                    for item in listing.list_files(parent_id).await? {
                        let folder = item.is_folder();
                        if let Some(name) = item.name {
                            names
                                .entry(name)
                                .and_modify(|kind| *kind |= folder)
                                .or_insert(folder);
                        }
                    }
                    entry.insert(names)
                }
            };
            if let Some(&folder) = names.get(name) {
                let remote = remote_path::cloud_child_path(root, parent);
                check_conflict(&remote, name, false, folder, policy)?;
            }
            let file = LocalUpload {
                path: &path,
                ..source
            };
            match upload_to_parent(&listing, file, parent_id, name, size, pb.clone()).await {
                Ok(saved_name) => {
                    log_uploaded(&saved_name);
                    names.entry(saved_name).or_insert(false);
                    Ok(())
                }
                Err(error) => {
                    // 云端可能已接受写入，下一个文件须重新列举父目录。
                    names_by_parent.remove(parent_id);
                    Err(error)
                }
            }
        }
        .await;
        complete_progress(pb.as_ref(), result.is_ok());
        match result {
            Ok(()) => uploaded += 1,
            Err(error) => {
                let failure = UploadFailure {
                    path: entry.rel_path.clone(),
                    error,
                };
                failures.push(failure);
                if client.execution.stopped() {
                    break;
                }
            }
        }
    }
    if !failures.is_empty() {
        return Err(UploadIncomplete { uploaded, failures }.into());
    }
    crate::success!("目录上传完成: 成功 {} 个文件", uploaded);
    Ok(())
}
