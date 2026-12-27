//! 下载个人云文件和目录到本地。
mod directory;
pub(crate) mod stream;
pub(super) mod transfer;

use self::directory::download_directory;
use self::transfer::{download_to_path, write_download};
use super::entry;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::{ClientError, invalid};
use crate::models::entry::Target;
use crate::progress::{ProgressFactory, complete_progress};
use crate::utils::file_version::FileVersion;
use crate::utils::path::safe_local;
use crate::utils::remote_path;
use std::path::{Path, PathBuf};

/// 下载同名文件时的发布策略。受管执行不允许无条件替换。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub enum DownloadConflict<'a> {
    /// 目标已存在时拒绝写入。
    #[default]
    Reject,
    /// 显式替换可写的普通文件。受管执行拒绝此选项。
    Overwrite,
    /// 仅在目标身份和摘要均未改变时替换单个文件。
    ReplaceIfUnchanged(&'a FileVersion),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DestinationMode {
    #[default]
    Auto,
    Exact,
    Directory,
}

/// 下载的保存位置和目录处理方式。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct DownloadOptions<'a> {
    /// 本地保存位置，省略时根据云端路径推导文件名。已有目录和以 `/` 结尾的路径默认会拼接云端名称。
    pub(crate) local_path: Option<&'a Path>,
    /// 允许递归下载目录。
    pub recursive: bool,
    /// 将本地路径直接用作目标，适用于将目录内容下载到已有目录。
    pub(crate) mode: DestinationMode,
    /// 本地文件冲突策略。
    pub conflict: DownloadConflict<'a>,
}

impl<'a> DownloadOptions<'a> {
    /// 精确落点，不追加名称。递归下载会直接在此目录下写入子项。
    #[must_use]
    pub fn with_exact_path(mut self, path: &'a Path) -> Self {
        self.local_path = Some(path);
        self.mode = DestinationMode::Exact;
        self
    }

    /// 目标目录，始终追加源名称，即使本地目录尚不存在。
    #[must_use]
    pub fn with_directory(mut self, path: &'a Path) -> Self {
        self.local_path = Some(path);
        self.mode = DestinationMode::Directory;
        self
    }

    /// 自动判断。已有目录或以本机路径分隔符结尾时追加源名称，否则使用精确路径。
    /// 三种位置设置以后一次为准。未指定时使用当前目录下的源名称。
    #[must_use]
    pub fn with_local_path(mut self, path: &'a Path) -> Self {
        self.local_path = Some(path);
        self.mode = DestinationMode::Auto;
        self
    }

    /// 允许递归下载目录，默认关闭。不能与单文件版本授权同时使用。
    #[must_use]
    pub fn with_recursive(mut self, recursive: bool) -> Self {
        self.recursive = recursive;
        self
    }

    /// 指定本地同名文件的处理方式。
    #[must_use]
    pub fn with_conflict(mut self, conflict: DownloadConflict<'a>) -> Self {
        self.conflict = conflict;
        self
    }

    /// 推导下载目标，便于在下载前检查本地路径。
    pub fn destination(&self, remote: &str) -> Result<PathBuf, ClientError> {
        let remote = remote_path::normalize(remote)?;
        Ok(self.destination_for_normalized_path(&remote))
    }

    fn destination_for_normalized_path(&self, remote: &str) -> PathBuf {
        let name = remote
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("download");
        self.destination_for_name(name)
    }

    fn destination_for_name(&self, name: &str) -> PathBuf {
        match self.local_path.filter(|path| !path.as_os_str().is_empty()) {
            Some(path)
                if self.mode == DestinationMode::Directory
                    || self.mode == DestinationMode::Auto
                        && (path.is_dir() || ends_in_separator(path)) =>
            {
                path.join(name)
            }
            Some(path) => path.to_owned(),
            None => PathBuf::from(name),
        }
    }

    async fn checked_destination(&self, remote: &str) -> Result<PathBuf, ClientError> {
        let destination = self.local_path.map(Path::to_owned);
        let mode = self.mode;
        let remote = remote.to_owned();
        tokio::task::spawn_blocking(move || {
            let options = DownloadOptions {
                local_path: destination.as_deref(),
                mode,
                ..Default::default()
            };
            let local = options.destination_for_normalized_path(&remote);
            safe_local(&local)?;
            Ok(local)
        })
        .await
        .map_err(ClientError::background)?
    }
}

fn ends_in_separator(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.ends_with(b"/") || cfg!(windows) && bytes.ends_with(b"\\")
}

/// 直接通过文件 ID 下载。仅在需要推导目标时使用云端返回的文件名。
async fn download_by_id(
    personal: &PersonalClient<'_>,
    id: &str,
    options: DownloadOptions<'_>,
    progress: Option<&ProgressFactory<'_>>,
) -> Result<PathBuf, ClientError> {
    let link = personal.download_link(id).await?;
    let name = link
        .name
        .as_deref()
        .filter(|name| remote_path::validate_name(name).is_ok());
    let local = if let Some(name) = name {
        options.checked_destination(name).await?
    } else {
        let path = options
            .local_path
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| invalid("下载响应缺少有效文件名，请指定本地文件路径"))?;
        if options.mode == DestinationMode::Directory
            || options.mode == DestinationMode::Auto
                && (ends_in_separator(path)
                    || tokio::fs::metadata(path).await.is_ok_and(|m| m.is_dir()))
        {
            return Err(invalid("下载响应缺少有效文件名，请指定本地文件路径"));
        }
        path.to_owned()
    };
    let pb = progress.and_then(|make| make(name.unwrap_or("云端文件"), 0));
    let result = write_download(link, &local, pb.clone(), None, options.conflict, None).await;
    complete_progress(pb.as_ref(), result.is_ok());
    result.map(|_| local)
}

pub(crate) async fn download(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    remote: Target,
    options: DownloadOptions<'_>,
    progress: Option<&ProgressFactory<'_>>,
) -> Result<PathBuf, ClientError> {
    if client.execution.managed() && matches!(options.conflict, DownloadConflict::Overwrite) {
        return Err(invalid("受管下载不允许无条件覆盖"));
    }
    if options.recursive && matches!(options.conflict, DownloadConflict::ReplaceIfUnchanged(_)) {
        return Err(invalid("文件版本授权仅支持单文件下载"));
    }
    let remote = if options.recursive {
        remote.with_policy(client.id_lookup_policy)?
    } else {
        remote
    };
    let local = match &remote {
        Target::Path(path) => {
            if path == "/" && !options.recursive {
                return Err(ClientError::new(
                    crate::ClientErrorDetail::UnsupportedDownloadDirectory,
                ));
            }
            Some(options.checked_destination(path).await?)
        }
        Target::Id(_) | Target::Located { .. } => {
            if let Some(path) = options.local_path {
                crate::utils::path::check_local_path(path).await?;
            }
            None
        }
    };
    let personal = PersonalClient::connect(config, client, ListingRetry::None).await?;
    if !options.recursive
        && let Target::Id(id) | Target::Located { id, .. } = &remote
    {
        return download_by_id(&personal, id, options, progress).await;
    }
    let target = entry::resolve_entry(&personal, remote).await?;
    let local = match local {
        Some(path) => path,
        None => options.checked_destination(&target.path).await?,
    };
    crate::debug!(
        "准备下载文件 remote={} local={}",
        target.path,
        local.display()
    );
    let entry = target.entry;
    if entry.is_folder() {
        if !options.recursive {
            return Err(ClientError::new(
                crate::ClientErrorDetail::UnsupportedDownloadDirectory,
            ));
        }
        return download_directory(
            &personal,
            target.path,
            entry.id,
            &local,
            progress,
            options.conflict,
        )
        .await;
    }

    let size = entry.size.and_then(|n| i64::try_from(n).ok());
    let pb = progress.and_then(|make| make(&target.path, entry.size.unwrap_or_default()));
    let result = download_to_path(
        &personal,
        &entry.id,
        &local,
        pb.clone(),
        size,
        options.conflict,
    )
    .await
    .map(|_| local);
    complete_progress(pb.as_ref(), result.is_ok());
    result
}
