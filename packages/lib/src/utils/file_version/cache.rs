//! 本地文件版本缓存和各平台的文件变更标识。
use super::FileVersion;
use crate::ClientError;
use std::{
    collections::HashMap,
    fs::File,
    path::Path,
    sync::{Arc, Mutex},
};

/// 进程内共享的本地文件摘要缓存，最多保存十万个版本。克隆共享同一缓存。
///
/// 只缓存实际读取并校验过的内容。文件系统须提供稳定的对象标识和高精度变更时间，
/// 否则重新读取内容。用于可信本地文件系统的重复扫描，不能用来授权覆盖。
#[derive(Clone, Default)]
pub struct FileVersionCache(Arc<Mutex<HashMap<Stamp, FileVersion>>>);

impl std::fmt::Debug for FileVersionCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileVersionCache").finish_non_exhaustive()
    }
}

impl FileVersionCache {
    /// 重新打开文件核对版本。缓存未命中时计算完整 SHA-256，读取期间版本变化则失败。
    pub async fn read(&self, path: impl AsRef<Path>) -> Result<FileVersion, ClientError> {
        let path = path.as_ref().to_owned();
        let cache = self.clone();
        tokio::task::spawn_blocking(move || FileVersion::capture_cached(&path, Some(&cache)))
            .await
            .map_err(ClientError::background)?
    }

    pub(super) fn get(&self, key: &Stamp) -> Option<FileVersion> {
        self.0.lock().ok()?.get(key).cloned()
    }

    pub(super) fn insert(&self, key: Stamp, value: FileVersion) {
        if let Ok(mut versions) = self.0.lock() {
            if versions.len() >= 100_000 {
                versions.clear();
            }
            versions.insert(key, value);
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
pub(super) struct Stamp {
    volume: u64,
    object: u128,
    changed: i128,
    modified: i128,
    size: u64,
}

// 同一文件系统时钟刻度内的连续修改可能产生相同时间。刚变更的版本不跨读取复用。
#[cfg(any(unix, windows))]
fn settled(changed_ns: i128) -> bool {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .is_ok_and(|now| changed_ns > 0 && now.as_nanos() as i128 - changed_ns > 1_000_000_000)
}

#[cfg(unix)]
pub(super) fn stamp(file: &File) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata().ok()?;
    let changed = i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec());
    if meta.ino() == 0 || meta.ctime_nsec() % 1_000_000 == 0 || !settled(changed) {
        return None;
    }
    Some(Stamp {
        volume: meta.dev(),
        object: meta.ino().into(),
        changed,
        modified: i128::from(meta.mtime()) * 1_000_000_000 + i128::from(meta.mtime_nsec()),
        size: meta.len(),
    })
}

#[cfg(windows)]
pub(super) fn stamp(file: &File) -> Option<Stamp> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_ID_INFO, FileBasicInfo, FileIdInfo, GetFileInformationByHandleEx,
    };
    let mut id = FILE_ID_INFO::default();
    let mut info = FILE_BASIC_INFO::default();
    // 句柄在查询期间保持打开，信息类与输出结构逐一对应。
    unsafe {
        if GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut id).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        ) == 0
            || GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                (&raw mut info).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            ) == 0
        {
            return None;
        }
    }
    let object = u128::from_le_bytes(id.FileId.Identifier);
    let changed_ns = (i128::from(info.ChangeTime) - 116_444_736_000_000_000) * 100;
    if object == 0
        || id.VolumeSerialNumber == 0
        || info.ChangeTime % 10_000 == 0
        || !settled(changed_ns)
    {
        return None;
    }
    Some(Stamp {
        volume: id.VolumeSerialNumber,
        object,
        changed: info.ChangeTime.into(),
        modified: info.LastWriteTime.into(),
        size: file.metadata().ok()?.len(),
    })
}

#[cfg(not(any(windows, unix)))]
pub(super) fn stamp(_: &File) -> Option<Stamp> {
    None
}
