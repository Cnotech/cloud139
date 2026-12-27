//! 递归下载前先检查整棵目录树的本地落点。
use super::transfer::{download_to_path, local_file_metadata};
use crate::client::api::personal::client::PersonalClient;
use crate::error::{ClientError, invalid};
use crate::progress::{ProgressFactory, complete_progress};
use crate::services::{directory as dirs, entry::ResolvedEntry};
use crate::utils::path::{check_destination_collisions, safe_local};
use std::path::{Path, PathBuf};

pub(super) async fn download_directory(
    personal: &PersonalClient<'_>,
    remote: String,
    id: String,
    local: &Path,
    progress: Option<&ProgressFactory<'_>>,
    conflict: super::DownloadConflict<'_>,
) -> Result<PathBuf, ClientError> {
    if tokio::fs::metadata(local)
        .await
        .is_ok_and(|meta| meta.is_file())
    {
        return Err(invalid(format!(
            "本地目标 {} 已存在且为文件",
            crate::display_native_path(local)
        )));
    }
    let entries = dirs::tree_with_listing(personal, remote.clone(), id).await?;
    let root = local.to_owned();
    let reject = matches!(conflict, super::DownloadConflict::Reject);
    let plan = tokio::task::spawn_blocking(move || {
        plan_directory_download(entries, &remote, &root, reject)
    })
    .await
    .map_err(ClientError::background)??;
    personal.http_client.execution.create_dirs(local).await?;
    let mut files = plan.iter().filter(|(node, _)| node.entry.is_file());
    let count = files.clone().count();
    let total = files.try_fold(0u64, |sum, (node, _)| sum.checked_add(node.entry.size?));
    for (ResolvedEntry { path, entry }, relative) in plan {
        let dest = local.join(relative);
        crate::utils::path::check_local_path(&dest).await?;
        if entry.is_folder() {
            personal.http_client.execution.create_dirs(&dest).await?;
        } else {
            let pb = progress.and_then(|make| make(&path, entry.size.unwrap_or_default()));
            if let Some(pb) = &pb {
                pb.set_batch(count, total);
            }
            let result = download_to_path(
                personal,
                &entry.id,
                &dest,
                pb.clone(),
                entry.size.and_then(|n| n.try_into().ok()),
                conflict,
            )
            .await;
            complete_progress(pb.as_ref(), result.is_ok());
            result.map_err(|error| {
                error.context(format!("下载 {} 失败；此前条目可能已完成", path))
            })?;
        }
    }
    Ok(local.to_owned())
}

fn plan_directory_download(
    entries: Vec<ResolvedEntry>,
    remote: &str,
    root: &Path,
    reject: bool,
) -> Result<Vec<(ResolvedEntry, PathBuf)>, ClientError> {
    let mut plan = Vec::with_capacity(entries.len());
    // 写入文件前检查所有目标路径。
    for node in entries {
        let rel = node
            .path
            .strip_prefix(remote.trim_end_matches('/'))
            .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?
            .trim_start_matches('/');
        let relative = PathBuf::from(rel);
        let dest = root.join(&relative);
        safe_local(&dest)?;
        if dest.exists() {
            if dest.is_dir() != node.entry.is_folder() {
                let kind = if node.entry.is_folder() {
                    "文件"
                } else {
                    "目录"
                };
                return Err(invalid(format!(
                    "本地路径 {} 已存在同名{kind}",
                    crate::display_native_path(&dest)
                )));
            }
            if !node.entry.is_folder() {
                local_file_metadata(&dest)?;
                if reject {
                    return Err(ClientError::local_io(
                        "本地目标文件",
                        &dest,
                        std::io::ErrorKind::AlreadyExists.into(),
                    ));
                }
            }
        }
        plan.push((node, relative));
    }
    let paths = plan
        .iter()
        .map(|(node, relative)| (relative.as_path(), node.entry.is_folder()));
    check_destination_collisions(root, paths).map_err(ClientError::from_anyhow)?;
    Ok(plan)
}
