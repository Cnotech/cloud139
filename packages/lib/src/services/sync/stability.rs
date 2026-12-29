//! 实际访问文件的主机负责探测。探测只反映当前时刻，不能代替发布前的版本复核。
#[cfg(windows)]
use crate::utils::file_version::windows_file_id;
use crate::{
    ClientError, ClientErrorDetail as Detail,
    download::{FileIdentity, FileVersion},
};
use std::{
    fs::{File, Metadata, OpenOptions},
    io,
    path::Path,
    time::{Duration, SystemTime},
};

/// 用来复核同步计划的本地普通文件快照，不持有文件锁。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalStamp {
    identity: FileIdentity,
    #[cfg(windows)]
    file_id: (u64, u64),
    modified: SystemTime,
    size: u64,
}

impl LocalStamp {
    pub(super) fn from_path(_path: &Path, meta: &Metadata) -> Result<Self, ClientError> {
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
            // 仅查询属性，不请求数据读写权限。占用检测留到实际探测时执行。
            OpenOptions::new()
                .access_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(_path)
                .map_err(classify)?
        };
        Self::from_metadata(
            meta,
            #[cfg(windows)]
            &file,
        )
    }

    fn from_metadata(meta: &Metadata, #[cfg(windows)] file: &File) -> Result<Self, ClientError> {
        Ok(Self {
            identity: FileIdentity::from_metadata(meta)?,
            #[cfg(windows)]
            file_id: windows_file_id(file).map_err(classify)?,
            modified: meta.modified()?,
            size: meta.len(),
        })
    }

    /// 非阻塞检测共享冲突、锁和距最后修改的时间。覆盖时还检查与写入冲突的读锁。
    pub fn inspect(path: &Path, replace: bool, stable_for: u32) -> Result<Self, ClientError> {
        crate::utils::path::safe_local(path)?;
        let initial = Self::from_path(path, &path.symlink_metadata().map_err(classify)?)?;
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                DELETE, FILE_SHARE_DELETE, FILE_SHARE_READ,
            };
            options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
            if replace {
                options.access_mode(0x80000000 | DELETE);
            }
        }
        let file = options.open(path).map_err(classify)?;
        probe(&file, replace)?;
        let opened = Self::from_metadata(
            &file.metadata()?,
            #[cfg(windows)]
            &file,
        )?;
        if initial != opened || initial != Self::from_path(path, &path.symlink_metadata()?)? {
            return Err(ClientError::new(Detail::FileChanging));
        }
        let elapsed = initial.modified.elapsed().unwrap_or_default();
        let left = Duration::from_secs(stable_for.into()).saturating_sub(elapsed);
        if !left.is_zero() {
            return Err(ClientError::new(Detail::FileUnstable(
                left.as_secs() as u32 + u32::from(left.subsec_nanos() != 0),
            )));
        }
        Ok(initial)
    }

    /// 重新检测锁及本地文件身份、大小和最后修改时间。
    pub fn confirm(&self, path: &Path, replace: bool) -> Result<(), ClientError> {
        if self != &Self::inspect(path, replace, 0)? {
            return Err(ClientError::new(Detail::FileChanging));
        }
        Ok(())
    }

    /// 在阻塞线程池中校验完整内容，读取期间有变化时放弃本次结果。
    pub async fn version(&self, path: &Path, replace: bool) -> Result<FileVersion, ClientError> {
        let result = FileVersion::read(path).await;
        self.confirm(path, replace)?;
        match result {
            Ok(v) if v.identity() == &self.identity => Ok(v),
            Err(e) if e.kind() != crate::ClientErrorKind::EntryChanged => Err(e),
            _ => Err(ClientError::new(Detail::FileChanging)),
        }
    }
}

fn classify(error: io::Error) -> ClientError {
    #[cfg(windows)]
    if matches!(error.raw_os_error(), Some(32 | 33)) {
        return ClientError::new(Detail::FileBusy);
    }
    error.into()
}

#[cfg(unix)]
fn probe(file: &File, replace: bool) -> Result<(), ClientError> {
    use std::os::fd::AsRawFd;
    let supported = |err: &io::Error| {
        ![
            libc::ENOSYS,
            libc::EOPNOTSUPP,
            libc::ENOTSUP,
            libc::EINVAL,
            libc::ENOLCK,
        ]
        .contains(&err.raw_os_error().unwrap_or_default())
    };
    // SAFETY: flock 仅含整数。零起点、零长度表示覆盖至文件末尾，F_GETLK 不设置记录锁。
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = if replace {
        libc::F_WRLCK
    } else {
        libc::F_RDLCK
    } as _;
    lock.l_whence = libc::SEEK_SET as _;
    // SAFETY: 文件描述符和查询结构在调用期间均有效。
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock) } < 0 {
        let err = io::Error::last_os_error();
        if supported(&err) {
            return Err(err.into());
        }
    } else if lock.l_type != libc::F_UNLCK as libc::c_short {
        return Err(ClientError::new(Detail::FileBusy));
    }
    // 只让本次打开的描述符持有瞬时锁，返回即关闭。
    let result = if replace {
        fs2::FileExt::try_lock_exclusive(file)
    } else {
        fs2::FileExt::try_lock_shared(file)
    };
    match result {
        Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
            Err(ClientError::new(Detail::FileBusy))
        }
        Err(err) if supported(&err) => Err(err.into()),
        _ => Ok(()),
    }
}

#[cfg(windows)]
fn probe(file: &File, replace: bool) -> Result<(), ClientError> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
    };
    let flags = LOCKFILE_FAIL_IMMEDIATELY | if replace { LOCKFILE_EXCLUSIVE_LOCK } else { 0 };
    // SAFETY: 同步文件句柄有效，零初始化结构指定偏移量 0。句柄关闭时仅释放本次探测锁。
    let ok = unsafe {
        LockFileEx(
            file.as_raw_handle(),
            flags,
            0,
            u32::MAX,
            u32::MAX,
            &mut std::mem::zeroed(),
        )
    };
    if ok == 0 {
        let err = io::Error::last_os_error();
        if !matches!(err.raw_os_error(), Some(1 | 50 | 120)) {
            return Err(classify(err));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_and_age() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, b"hello").unwrap();
        let first = LocalStamp::inspect(&path, false, 0).unwrap();
        assert!(matches!(
            LocalStamp::inspect(&path, false, 60).unwrap_err().detail(),
            Detail::FileUnstable(59..=60)
        ));
        std::fs::rename(&path, dir.path().join("old")).unwrap();
        std::fs::write(&path, b"world").unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTimesExt;
            // 强制复现同大小、同时间戳的替换，避免测试依赖文件系统时钟精度。
            let old = dir.path().join("old").metadata().unwrap();
            let times = std::fs::FileTimes::new()
                .set_created(old.created().unwrap())
                .set_modified(old.modified().unwrap());
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_times(times)
                .unwrap();
            let current = LocalStamp::inspect(&path, false, 0).unwrap();
            assert_eq!(first.identity, current.identity);
            assert_ne!(first.file_id, current.file_id);
        }
        assert!(matches!(
            first.confirm(&path, false).unwrap_err().detail(),
            Detail::FileChanging
        ));
    }
    #[cfg(unix)]
    #[test]
    fn detects_record_lock_from_another_process() {
        const PATH: &str = "CLOUD139_TEST_RECORD_LOCK";
        if let Some(path) = std::env::var_os(PATH) {
            for replace in [false, true] {
                assert!(matches!(
                    LocalStamp::inspect(Path::new(&path), replace, 0)
                        .unwrap_err()
                        .detail(),
                    Detail::FileBusy
                ));
            }
            return;
        }
        use std::os::fd::AsRawFd;
        let f = tempfile::NamedTempFile::new().unwrap();
        // SAFETY: 整型字段全部清零后设置字节范围，调用期间文件保持打开。
        let mut lock: libc::flock = unsafe { std::mem::zeroed() };
        lock.l_type = libc::F_WRLCK as _;
        lock.l_whence = libc::SEEK_SET as _;
        lock.l_start = 7;
        lock.l_len = 3;
        // SAFETY: 非阻塞设置本测试进程的记录锁。
        assert_eq!(
            unsafe { libc::fcntl(f.as_file().as_raw_fd(), libc::F_SETLK, &lock) },
            0
        );
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "services::sync::stability::tests::detects_record_lock_from_another_process",
            ])
            .env(PATH, f.path())
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[cfg(windows)]
    #[test]
    fn windows_checks_sharing_and_byte_ranges() {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::LockFile;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared");
        std::fs::write(&path, b"12345678").unwrap();
        let metadata = path.symlink_metadata().unwrap();
        let exclusive = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let scanned = LocalStamp::from_path(&path, &metadata).unwrap();
        assert!(matches!(
            LocalStamp::inspect(&path, false, 0).unwrap_err().detail(),
            Detail::FileBusy
        ));
        drop(exclusive);
        let shared = File::open(&path).unwrap();
        scanned.confirm(&path, false).unwrap();
        // SAFETY: 有效同步句柄，锁住偏移量 3 处的单个字节。
        assert_ne!(unsafe { LockFile(shared.as_raw_handle(), 3, 0, 1, 0) }, 0);
        assert!(matches!(
            LocalStamp::inspect(&path, false, 0).unwrap_err().detail(),
            Detail::FileBusy
        ));
        drop(shared);
        LocalStamp::inspect(&path, true, 0).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn occupied_then_remaining_age() {
        let file = tempfile::NamedTempFile::new().unwrap();
        filetime::set_file_mtime(
            file.path(),
            filetime::FileTime::from_system_time(SystemTime::now() - Duration::from_secs(50)),
        )
        .unwrap();
        fs2::FileExt::try_lock_exclusive(file.as_file()).unwrap();
        assert!(matches!(
            LocalStamp::inspect(file.path(), false, 0)
                .unwrap_err()
                .detail(),
            Detail::FileBusy
        ));
        fs2::FileExt::unlock(file.as_file()).unwrap();
        assert!(matches!(
            LocalStamp::inspect(file.path(), false, 60)
                .unwrap_err()
                .detail(),
            Detail::FileUnstable(9..=10)
        ));
    }
}
