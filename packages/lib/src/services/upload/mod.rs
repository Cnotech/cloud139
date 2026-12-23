//! 上传本地文件和目录到个人云。

mod directory;
mod stream;
pub(crate) use stream::{StreamUpload, upload_stream};
pub(super) mod transfer;

use self::directory::upload_personal_tree;
use self::transfer::transfer_to_parent;
use super::directory as dirs;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::{ClientError, invalid};
use crate::instance::UploadOptions;
use crate::progress::{Progress, ProgressFactory, complete_progress};
use crate::utils::{path::safe_local, remote_path};
use std::path::Path;

pub(crate) async fn upload_path(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    local: &Path,
    remote: &str,
    options: UploadOptions,
    progress: Option<&ProgressFactory<'_>>,
) -> Result<String, ClientError> {
    let metadata = match tokio::fs::metadata(local).await {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ClientError::FileNotFound);
        }
        result => result?,
    };
    crate::utils::path::check_local_path(local).await?;
    if metadata.is_dir() {
        return upload_personal_tree(config, client, local, remote, options, progress).await;
    }
    if !metadata.is_file() {
        return Err(invalid("只支持普通文件或目录"));
    }
    let file_name = local
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(ClientError::InvalidFilePath)?;
    let file_size = i64::try_from(metadata.len()).map_err(|_| invalid("文件过大"))?;
    let remote_dir = remote.trim_end_matches('/');
    crate::debug!(
        "准备上传文件 local={} remote={}/{}",
        local.display(),
        remote_dir,
        file_name
    );
    crate::debug!("已读取本地文件大小 size_bytes={}", file_size);

    let pb = progress.and_then(|make| make(file_name, file_size as u64));
    upload_personal_file(
        config,
        client,
        local,
        remote_dir,
        file_name,
        options.force,
        pb,
    )
    .await
}

pub(crate) async fn upload_size(path: &Path) -> Result<i64, ClientError> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || checked_upload_size(&path))
        .await
        .map_err(ClientError::background)?
}

/// 检查路径是否指向安全可用的普通文件，并返回其当前大小（字节）。
pub(crate) fn checked_upload_size(path: &Path) -> Result<i64, ClientError> {
    safe_local(path)?;
    let metadata = std::fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(invalid("只支持普通文件；目录请使用递归上传"));
    }
    i64::try_from(metadata.len()).map_err(|_| invalid("文件过大"))
}

/// 将单个本地文件上传到已有的 `remote_path` 目录，使用指定的 `file_name`。
///
/// `file_size` 必须为非负数，传输使用重新读取的文件大小。
/// `force` 允许云端为同名新文件分配名称，遇到同名目录仍会报错。
#[cfg(test)]
pub(crate) async fn upload_file_for_test(
    config: &Config,
    local_path: &Path,
    remote_path: &str,
    file_name: &str,
    file_size: i64,
    force: bool,
    pb: Option<Progress>,
) -> Result<(), ClientError> {
    let config = PersonalConfig::new(config)?;
    if file_size < 0 {
        return Err(invalid("无效文件大小"));
    }
    upload_personal_file(
        config,
        &HttpClientWrapper::new()?,
        local_path,
        remote_path,
        file_name,
        force,
        pb,
    )
    .await
    .map(|_| ())
}

async fn upload_personal_file(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    local_path: &Path,
    remote_path: &str,
    file_name: &str,
    force: bool,
    pb: Option<Progress>,
) -> Result<String, ClientError> {
    let result = async {
        remote_path::validate_name(file_name)?;
        upload_size(local_path).await?;
        let remote_path = remote_path::normalize(remote_path)?;
        let listing = PersonalClient::connect(config, client, ListingRetry::DIRECTORY).await?;
        let parent = dirs::directory_with_listing(&listing, &remote_path).await?;
        let saved =
            upload_file(&listing, local_path, &parent, file_name, force, pb.clone()).await?;
        Ok(remote_path::cloud_child_path(&remote_path, &saved))
    }
    .await;
    complete_progress(pb.as_ref(), result.is_ok());
    result
}

async fn upload_file(
    listing: &PersonalClient<'_>,
    path: &Path,
    parent_id: &str,
    name: &str,
    force: bool,
    pb: Option<Progress>,
) -> Result<String, ClientError> {
    let size = upload_size(path).await?;
    let items = listing.list_files(parent_id).await?;
    check_upload_conflicts(
        items
            .iter()
            .filter(|item| item.name.as_deref() == Some(name))
            .map(|item| item.is_folder()),
        force,
    )?;
    let saved_name = upload_to_parent(listing, path, parent_id, name, size, pb.clone()).await?;
    log_uploaded(&saved_name);
    Ok(saved_name)
}

fn check_upload_conflicts(
    same_name_entries: impl IntoIterator<Item = bool>,
    force: bool,
) -> Result<(), ClientError> {
    for folder in same_name_entries {
        if folder {
            return Err(invalid("云端同名目录阻止上传文件"));
        }
        if !force {
            return Err(ClientError::ForceRequired);
        }
    }
    Ok(())
}

async fn upload_to_parent(
    personal: &PersonalClient<'_>,
    local_path: &std::path::Path,
    parent_file_id: &str,
    file_name: &str,
    file_size: i64,
    pb: Option<Progress>,
) -> Result<String, ClientError> {
    let uploaded = transfer_to_parent(
        personal,
        local_path,
        parent_file_id,
        file_name,
        file_size,
        pb,
    )
    .await?;
    if let Some(name) = uploaded.name {
        return Ok(name);
    }
    let files = personal
        .with_listing_retry(ListingRetry::None)
        .list_files(parent_file_id)
        .await?;
    files
        .into_iter()
        .find(|item| item.file_id.as_deref() == Some(&uploaded.id) && !item.is_folder())
        .and_then(|item| item.name)
        .ok_or_else(|| ClientError::Api("上传已提交，但无法确认云端文件名称".into()))
}

pub(super) fn log_uploaded(name: &str) {
    crate::success!("上传完成: {name}");
}
