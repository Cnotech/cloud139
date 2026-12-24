//! 下载个人云文件和目录到本地。
mod directory;
pub(crate) mod stream;
pub(super) mod transfer;

use self::directory::download_directory;
use self::transfer::{download_personal, download_to_path, write_download};
use super::entry;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::{ClientError, invalid};
use crate::models::entry::Target;
use crate::progress::{ProgressFactory, complete_progress};
use crate::utils::path::safe_local;
use crate::utils::remote_path;
use std::path::{Path, PathBuf};

/// 下载的保存位置和目录处理方式。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct DownloadOptions<'a> {
    /// 本地保存位置，省略时根据云端路径推导文件名。已有目录和以 `/` 结尾的路径默认会拼接云端名称。
    pub local_path: Option<&'a Path>,
    /// 允许递归下载目录。
    pub recursive: bool,
    /// 将本地路径直接用作目标，适用于将目录内容下载到已有目录。
    pub exact_destination: bool,
}

impl<'a> DownloadOptions<'a> {
    /// 下载到指定路径。递归下载时直接将内容写入该目录。
    pub fn to_path(local_path: &'a Path) -> Self {
        Self {
            local_path: Some(local_path),
            exact_destination: true,
            ..Self::default()
        }
    }

    /// 允许递归下载目录。
    #[must_use]
    pub fn with_recursive(mut self) -> Self {
        self.recursive = true;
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
                if !self.exact_destination
                    && (path.is_dir() || path.as_os_str().as_encoded_bytes().ends_with(b"/")) =>
            {
                path.join(name)
            }
            Some(path) => path.to_owned(),
            None => PathBuf::from(name),
        }
    }

    async fn checked_destination(&self, remote: &str) -> Result<PathBuf, ClientError> {
        let destination = self.local_path.map(Path::to_owned);
        let exact_destination = self.exact_destination;
        let remote = remote.to_owned();
        tokio::task::spawn_blocking(move || {
            let options = DownloadOptions {
                local_path: destination.as_deref(),
                exact_destination,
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
        if !options.exact_destination
            && (path.as_os_str().as_encoded_bytes().ends_with(b"/")
                || tokio::fs::metadata(path).await.is_ok_and(|m| m.is_dir()))
        {
            return Err(invalid("下载响应缺少有效文件名，请指定本地文件路径"));
        }
        path.to_owned()
    };
    let pb = progress.and_then(|make| make(name.unwrap_or("云端文件"), 0));
    let result = write_download(link, &local, pb.clone(), None).await;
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
    let local = match &remote {
        Target::Path(path) => {
            if path == "/" && !options.recursive {
                return Err(ClientError::UnsupportedDownloadDirectory);
            }
            Some(options.checked_destination(path).await?)
        }
        Target::Id(_) => {
            if let Some(path) = options.local_path {
                crate::utils::path::check_local_path(path).await?;
            }
            None
        }
    };
    let personal = PersonalClient::connect(config, client, ListingRetry::None).await?;
    if !options.recursive
        && let Target::Id(id) = &remote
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
            return Err(ClientError::UnsupportedDownloadDirectory);
        }
        return download_directory(&personal, target.path, entry.id, &local, progress).await;
    }

    let size = entry.size.and_then(|n| i64::try_from(n).ok());
    let pb = progress.and_then(|make| make(&target.path, entry.size.unwrap_or_default()));
    let result = if options.exact_destination {
        download_to_path(&personal, &entry.id, &local, pb.clone(), size)
            .await
            .map(|_| local)
    } else {
        download_personal(&personal, &target.path, &entry.id, &local, pb.clone(), size).await
    };
    complete_progress(pb.as_ref(), result.is_ok());
    result
}
