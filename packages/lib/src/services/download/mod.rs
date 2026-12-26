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
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// 预览时记录的本地文件身份和 SHA-256。替换前重新检查。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileVersion {
    /// 文件系统对象及版本标识。
    pub identity: String,
    /// 文件的预览内容摘要。
    pub sha256: String,
}

impl FileVersion {
    /// 读取可与同一个本地文件交叉检查的元数据。
    pub fn from_metadata(metadata: &std::fs::Metadata) -> std::io::Result<Self> {
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "目标不是普通文件",
            ));
        }
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            format!(
                "{}:{}:{}:{}:{}",
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
                metadata.len()
            )
        };
        #[cfg(not(unix))]
        let identity = format!(
            "{:?}:{:?}:{}",
            metadata.created()?,
            metadata.modified()?,
            metadata.len()
        );
        Ok(Self {
            identity,
            sha256: String::new(),
        })
    }

    fn verify(&self, path: &Path) -> Result<(), ClientError> {
        use std::io::Read;
        let before = Self::from_metadata(&path.symlink_metadata()?)?;
        if before.identity != self.identity {
            return Err(invalid("下载目标身份已变化"));
        }
        let mut file = std::fs::File::open(path)?;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 65536];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
        }
        let after = Self::from_metadata(&path.symlink_metadata()?)?;
        if after.identity != self.identity || hex::encode(hash.finalize()) != self.sha256 {
            return Err(invalid("下载目标内容已变化"));
        }
        Ok(())
    }
}

tokio::task_local! { static REPLACEMENT: FileVersion; }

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
    pub(crate) replacement: Option<&'a FileVersion>,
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

    /// 仅在现有文件仍与预览时身份和摘要一致时发布替换。用于受管执行。
    #[must_use]
    pub fn with_replacement(mut self, version: &'a FileVersion) -> Self {
        self.replacement = Some(version);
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
    let operation = write_download(link, &local, pb.clone(), None);
    let result = if let Some(replacement) = options.replacement {
        REPLACEMENT.scope(replacement.clone(), operation).await
    } else {
        operation.await
    };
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
    if options.recursive && options.replacement.is_some() {
        return Err(invalid("文件版本授权仅支持单文件下载"));
    }
    let remote = if options.recursive {
        remote.require_path()?
    } else {
        remote
    };
    let local = match &remote {
        Target::Path(path) => {
            if path == "/" && !options.recursive {
                return Err(ClientError::UnsupportedDownloadDirectory);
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
            return Err(ClientError::UnsupportedDownloadDirectory);
        }
        return download_directory(&personal, target.path, entry.id, &local, progress).await;
    }

    let size = entry.size.and_then(|n| i64::try_from(n).ok());
    let pb = progress.and_then(|make| make(&target.path, entry.size.unwrap_or_default()));
    let operation = async {
        if options.exact_destination {
            download_to_path(&personal, &entry.id, &local, pb.clone(), size)
                .await
                .map(|_| local)
        } else {
            download_personal(&personal, &target.path, &entry.id, &local, pb.clone(), size).await
        }
    };
    let result = if let Some(replacement) = options.replacement {
        REPLACEMENT.scope(replacement.clone(), operation).await
    } else {
        operation.await
    };
    complete_progress(pb.as_ref(), result.is_ok());
    result
}
