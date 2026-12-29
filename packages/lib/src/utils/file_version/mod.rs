//! 本地文件身份、内容摘要及版本校验。
pub(crate) mod cache;

use self::cache::FileVersionCache;
use crate::error::{ClientError, invalid};
use sha2::{Digest, Sha256};
use std::path::Path;

/// 卷序列号与文件索引可区分时间戳、长度相同的不同文件。
#[cfg(windows)]
pub(crate) fn windows_file_id(file: &std::fs::File) -> std::io::Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: 句柄在查询期间保持打开，输出结构可写。
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((info.dwVolumeSerialNumber.into(), index))
}

/// 本地普通文件的文件系统身份和元数据版本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileIdentity(String);

impl FileIdentity {
    /// 供队列保存在本机，格式不用于跨平台比较。
    pub fn as_str(&self) -> &str {
        &self.0
    }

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
        Ok(Self(identity))
    }
}

/// 覆盖前校验的本地文件身份和完整 SHA-256。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileVersion {
    identity: FileIdentity,
    sha256: [u8; 32],
}

impl FileVersion {
    /// 组合已取得的文件身份和二进制 SHA-256。
    pub fn new(identity: FileIdentity, sha256: [u8; 32]) -> Self {
        Self { identity, sha256 }
    }

    /// 从已保存的身份与十六进制摘要恢复版本。替换前仍复核磁盘内容。
    pub fn from_parts(identity: &str, sha256: &str) -> Result<Self, ClientError> {
        if identity.trim().is_empty() {
            return Err(invalid("本地文件身份为空"));
        }
        let mut digest = [0; 32];
        hex::decode_to_slice(sha256, &mut digest).map_err(|_| invalid("本地文件 SHA-256 无效"))?;
        Ok(Self::new(FileIdentity(identity.to_owned()), digest))
    }

    /// 在阻塞线程池中读取完整文件，并核对读取前后的身份。
    pub async fn read(path: impl AsRef<Path>) -> Result<Self, ClientError> {
        let path = path.as_ref().to_owned();
        tokio::task::spawn_blocking(move || Self::capture(&path))
            .await
            .map_err(ClientError::background)?
    }

    /// 文件系统身份。
    pub fn identity(&self) -> &FileIdentity {
        &self.identity
    }

    /// 完整文件摘要。
    pub fn sha256(&self) -> &[u8; 32] {
        &self.sha256
    }

    pub(crate) fn capture(path: &Path) -> Result<Self, ClientError> {
        Self::capture_cached(path, None)
    }

    fn capture_cached(path: &Path, cache: Option<&FileVersionCache>) -> Result<Self, ClientError> {
        use std::io::Read;
        crate::utils::path::safe_local(path)?;
        let before = FileIdentity::from_metadata(&path.symlink_metadata()?)?;
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        if cache.is_some() {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
        }
        let mut file = match options.open(path) {
            Ok(file) => file,
            Err(_) if cache.is_some() => return Self::capture(path),
            Err(error) => return Err(error.into()),
        };
        if FileIdentity::from_metadata(&file.metadata()?)? != before {
            return Err(ClientError::new(crate::ClientErrorDetail::EntryChanged(
                "下载目标身份已变化".into(),
            )));
        }
        let stamp = cache.and_then(|_| cache::stamp(&file));
        if let (Some(cache), Some(stamp)) = (cache, &stamp)
            && let Some(version) = cache.get(stamp)
            && version.identity == before
            && cache::stamp(&file).as_ref() == Some(stamp)
            && FileIdentity::from_metadata(&path.symlink_metadata()?)? == before
        {
            return Ok(version);
        }
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 65536];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
        }
        if FileIdentity::from_metadata(&path.symlink_metadata()?)? != before
            || FileIdentity::from_metadata(&file.metadata()?)? != before
            || stamp.is_some() && stamp != cache::stamp(&file)
        {
            return Err(ClientError::new(crate::ClientErrorDetail::EntryChanged(
                "本地文件在校验期间已变化".into(),
            )));
        }
        let version = Self::new(before, hash.finalize().into());
        if let (Some(cache), Some(stamp)) = (cache, stamp) {
            cache.insert(stamp, version.clone());
        }
        Ok(version)
    }

    pub(crate) fn verify(&self, path: &Path) -> Result<(), ClientError> {
        crate::sync::LocalStamp::inspect(path, true, 0)?;
        if &Self::capture(path)? != self {
            return Err(ClientError::new(crate::ClientErrorDetail::EntryChanged(
                "下载目标身份或内容已变化".into(),
            )));
        }
        Ok(())
    }
}
