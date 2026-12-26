use crate::error::{ClientError, invalid};
use sha2::{Digest, Sha256};
use std::path::Path;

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

    fn capture(path: &Path) -> Result<Self, ClientError> {
        use std::io::Read;
        crate::utils::path::safe_local(path)?;
        let before = FileIdentity::from_metadata(&path.symlink_metadata()?)?;
        let mut file = std::fs::File::open(path)?;
        if FileIdentity::from_metadata(&file.metadata()?)? != before {
            return Err(invalid("下载目标身份已变化"));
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
        if FileIdentity::from_metadata(&path.symlink_metadata()?)? != before {
            return Err(invalid("下载目标身份已变化"));
        }
        Ok(Self::new(before, hash.finalize().into()))
    }

    pub(super) fn verify(&self, path: &Path) -> Result<(), ClientError> {
        if &Self::capture(path)? != self {
            return Err(invalid("下载目标身份或内容已变化"));
        }
        Ok(())
    }
}
