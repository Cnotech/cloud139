//! 上传本地文件和目录到个人云。

mod directory;
mod stream;
pub use stream::UploadedFile;
pub(crate) use stream::{StreamUpload, upload_stream};
pub(super) mod transfer;

use self::directory::upload_personal_tree;
use self::transfer::transfer_to_parent;
use super::directory as dirs;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::{ClientError, invalid};
use crate::progress::{Progress, ProgressFactory, complete_progress};
use crate::services::conflict::{ConflictPolicy, check_conflict};
use crate::utils::file_version::cache::FileVersionCache;
use crate::utils::{path::safe_local, remote_path};
use std::path::Path;

/// 预览确认的云端普通文件版本。
#[derive(Clone, PartialEq, Eq)]
pub struct RemoteFileVersion {
    id: String,
    sha256: String,
}

impl std::fmt::Debug for RemoteFileVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteFileVersion").finish_non_exhaustive()
    }
}

impl RemoteFileVersion {
    /// 校验非根标识和 64 位十六进制 SHA-256。
    pub fn new(id: &str, sha256: &str) -> Result<Self, ClientError> {
        if !crate::protocol::is_non_root_file_id(id)
            || sha256.len() != 64
            || !sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid("云端文件标识或 SHA-256 无效"));
        }
        Ok(Self {
            id: id.to_owned(),
            sha256: sha256.to_ascii_lowercase(),
        })
    }
}

/// 上传普通文件或目录时的同名处理方式。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum UploadConflict {
    /// 拒绝同名。
    #[default]
    Reject,
    /// 允许云端为同名普通文件分配新名称。
    AllowFileConflict,
    /// 仅在目标路径、标识及摘要仍匹配时，暂存上传并备份旧文件后替换。
    ReplaceIfUnchanged(RemoteFileVersion),
}

impl From<ConflictPolicy> for UploadConflict {
    fn from(policy: ConflictPolicy) -> Self {
        match policy {
            ConflictPolicy::Reject => Self::Reject,
            ConflictPolicy::AllowFileConflict => Self::AllowFileConflict,
        }
    }
}

/// 上传目录的布局和同名文件处理方式。
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct UploadOptions {
    /// 同名文件处理策略，默认拒绝冲突。
    pub conflict: UploadConflict,
    /// 上传目录时只包含目录下的条目。默认也包含源目录本身。
    pub contents_only: bool,
    versions: Option<FileVersionCache>,
}

impl UploadOptions {
    /// 仅上传目录中的内容，不在目标下新建同名顶层目录。默认关闭。
    #[must_use]
    pub fn with_contents_only(mut self, contents_only: bool) -> Self {
        self.contents_only = contents_only;
        self
    }

    /// 允许上传前复用同一可信本地文件版本的摘要。默认重新计算。
    /// 分片传输仍校验实际字节。条件替换仍独立核对远端旧版本。
    #[must_use]
    pub fn with_version_cache(mut self, cache: FileVersionCache) -> Self {
        self.versions = Some(cache);
        self
    }

    /// 指定同名文件处理方式。条件替换仅支持单个普通文件。
    #[must_use]
    pub fn with_conflict(mut self, conflict: impl Into<UploadConflict>) -> Self {
        self.conflict = conflict.into();
        self
    }
}

/// 仅在本次路径上传中借用版本缓存，目录内的文件沿用同一缓存。
pub(super) struct LocalUpload<'a> {
    pub(super) path: &'a Path,
    versions: Option<&'a FileVersionCache>,
}

impl<'a> LocalUpload<'a> {
    pub(super) fn uncached(path: &'a Path) -> Self {
        Self {
            path,
            versions: None,
        }
    }
}

pub(crate) async fn upload_path(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    local: &Path,
    remote: &str,
    options: UploadOptions,
    progress: Option<&ProgressFactory<'_>>,
) -> Result<String, ClientError> {
    let source = LocalUpload {
        path: local,
        versions: options.versions.as_ref(),
    };
    let metadata = match tokio::fs::metadata(local).await {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ClientError::new(crate::ClientErrorDetail::FileNotFound));
        }
        result => result.map_err(|err| ClientError::local_io("本地源路径", local, err))?,
    };
    crate::utils::path::check_local_path(local).await?;
    let policy = match options.conflict {
        UploadConflict::Reject => ConflictPolicy::Reject,
        UploadConflict::AllowFileConflict => ConflictPolicy::AllowFileConflict,
        UploadConflict::ReplaceIfUnchanged(version) => {
            if options.contents_only || !metadata.is_file() || remote.ends_with('/') {
                return Err(invalid("云端版本授权仅支持单文件替换"));
            }
            let pb = progress.and_then(|make| make(remote, metadata.len()));
            let result = super::sync::publish::replace_confirmed_file(
                config,
                client,
                source,
                remote,
                &version.id,
                &version.sha256,
                pb.clone(),
            )
            .await;
            complete_progress(pb.as_ref(), result.is_ok());
            return result;
        }
    };
    if metadata.is_dir() {
        return upload_personal_tree(
            config,
            client,
            source,
            remote,
            options.contents_only,
            policy,
            progress,
        )
        .await;
    }
    if !metadata.is_file() {
        return Err(invalid("只支持普通文件或目录"));
    }
    let file_name = local
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
    let file_size = i64::try_from(metadata.len()).map_err(|_| invalid("文件过大"))?;
    crate::debug!("准备上传文件 local={} remote={}", local.display(), remote);
    crate::debug!("已读取本地文件大小 size_bytes={}", file_size);

    let pb = progress.and_then(|make| make(file_name, file_size as u64));
    upload_personal_file(config, client, source, remote, file_name, policy, pb).await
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

async fn upload_personal_file(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    source: LocalUpload<'_>,
    remote_path: &str,
    file_name: &str,
    policy: ConflictPolicy,
    pb: Option<Progress>,
) -> Result<String, ClientError> {
    let result = async {
        remote_path::validate_name(file_name)?;
        let size = upload_size(source.path).await?;
        let directory_only = matches!(remote_path.rsplit('/').next(), Some("" | "." | ".."));
        let remote = remote_path::normalize(remote_path)?;
        let listing = PersonalClient::connect(config, client, ListingRetry::DIRECTORY).await?;
        let target =
            resolve_file_target(&listing, &remote, directory_only, file_name, policy).await?;
        let saved = upload_to_parent(
            &listing,
            source,
            &target.parent_id,
            target.name,
            size,
            pb.clone(),
        )
        .await?;
        log_uploaded(&saved);
        Ok(remote_path::cloud_child_path(target.directory, &saved))
    }
    .await;
    complete_progress(pb.as_ref(), result.is_ok());
    result
}

struct FileTarget<'a> {
    parent_id: String,
    directory: &'a str,
    name: &'a str,
}

async fn resolve_file_target<'a>(
    listing: &PersonalClient<'_>,
    remote: &'a str,
    directory_only: bool,
    local_name: &'a str,
    policy: ConflictPolicy,
) -> Result<FileTarget<'a>, ClientError> {
    let missing_directory = |path: &str, error| match error {
        ClientError {
            detail: crate::ClientErrorDetail::FileNotFound,
            ..
        } => ClientError::new(crate::ClientErrorDetail::UploadDirectoryNotFound {
            path: path.to_owned(),
            source: Box::new(error),
        }),
        _ => error,
    };
    let parent_id = if directory_only || remote == "/" {
        dirs::directory_with_listing(listing, remote)
            .await
            .map_err(|err| missing_directory(remote, err))?
    } else {
        let (directory, name) = remote
            .rsplit_once('/')
            .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
        let directory = if directory.is_empty() { "/" } else { directory };
        let (parent_id, item) = listing
            .resolve_destination(remote)
            .await
            .map_err(|err| missing_directory(directory, err))?;
        match item {
            Some(entry) if entry.is_folder() => entry
                .file_id
                .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?,
            existing => {
                // 已经查过目标名称，直接用父目录 ID 创建文件，无需再列目录或改名。
                if let Some(item) = existing {
                    check_conflict(directory, name, false, item.is_folder(), policy)?;
                }
                return Ok(FileTarget {
                    parent_id,
                    directory,
                    name,
                });
            }
        }
    };

    let items = listing.list_files(&parent_id).await?;
    check_upload_conflicts(
        remote,
        local_name,
        items
            .iter()
            .filter(|item| item.name.as_deref() == Some(local_name))
            .map(|item| item.is_folder()),
        policy,
    )?;
    Ok(FileTarget {
        parent_id,
        directory: remote,
        name: local_name,
    })
}

fn check_upload_conflicts(
    directory: &str,
    name: &str,
    same_name_entries: impl IntoIterator<Item = bool>,
    policy: ConflictPolicy,
) -> Result<(), ClientError> {
    for folder in same_name_entries {
        check_conflict(directory, name, false, folder, policy)?;
    }
    Ok(())
}

async fn upload_to_parent(
    personal: &PersonalClient<'_>,
    source: LocalUpload<'_>,
    parent_file_id: &str,
    file_name: &str,
    file_size: i64,
    pb: Option<Progress>,
) -> Result<String, ClientError> {
    let uploaded =
        transfer_to_parent(personal, source, parent_file_id, file_name, file_size, pb).await?;
    if let Some(name) = uploaded
        .name
        .filter(|n| remote_path::validate_name(n).is_ok())
    {
        return Ok(name);
    }
    let files = personal
        .with_listing_retry(ListingRetry::None)
        .list_files(parent_file_id)
        .await
        .map_err(ClientError::uncertain)?;
    files
        .into_iter()
        .find(|item| item.file_id.as_deref() == Some(&uploaded.id) && !item.is_folder())
        .and_then(|item| item.name)
        .filter(|n| remote_path::validate_name(n).is_ok())
        .ok_or_else(|| {
            ClientError::new(crate::ClientErrorDetail::OutcomeUnknown(
                "上传已提交，但无法确认云端文件名称".into(),
            ))
        })
}

pub(super) fn log_uploaded(name: &str) {
    crate::success!("上传完成: {name}");
}

/// 将单个本地文件上传到已有的 `remote_path` 目录，使用指定的 `file_name`。
///
/// `file_size` 必须为非负数，传输使用重新读取的文件大小。
/// `ConflictPolicy::AllowFileConflict` 允许云端为同名新文件分配名称，遇到同名目录仍会报错。
#[cfg(test)]
pub(crate) async fn upload_file_for_test(
    config: &Config,
    local_path: &Path,
    remote_path: &str,
    file_name: &str,
    file_size: i64,
    policy: ConflictPolicy,
    pb: Option<Progress>,
) -> Result<(), ClientError> {
    let config = PersonalConfig::new(config)?;
    if file_size < 0 {
        return Err(invalid("无效文件大小"));
    }
    upload_personal_file(
        config,
        &HttpClientWrapper::new()?,
        LocalUpload::uncached(local_path),
        remote_path,
        file_name,
        policy,
        pb,
    )
    .await
    .map(|_| ())
}
