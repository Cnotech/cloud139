use crate::config::error::ConfigWriteError;
use cloud139::config::cli_support::{prepare_save_path, read_config};
use sha2::{Digest, Sha256};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use windows_sys::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

pub(in crate::config) struct ConfigLock {
    release: Option<Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

fn mutex_name(path: &Path) -> Result<String, ConfigWriteError> {
    let path = prepare_save_path(path)?;
    // canonicalize 解析符号链接、相对路径及已有文件的路径别名。
    // 大小写归一避免首次创建前后因拼写大小写不同而使用不同互斥量。
    let normalized = path.to_string_lossy().to_lowercase();
    Ok(format!(
        "Global\\cloud139-config-{}",
        hex::encode(Sha256::digest(normalized.as_bytes()))
    ))
}

impl ConfigLock {
    pub(in crate::config) fn acquire(path: &Path) -> Result<Self, ConfigWriteError> {
        let name = mutex_name(path)?;
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::channel();
        // Win32 互斥量属于线程。专用线程持锁，保证跨 await 或跨线程
        // 丢弃 ConfigLock 时，仍由获得互斥量的原线程释放。
        let worker = thread::Builder::new()
            .name("config-lock".into())
            .spawn(move || match MutexOwner::acquire(&name) {
                Ok(_owner) => {
                    if ready_tx.send(Ok(())).is_ok() {
                        let _ = release_rx.recv();
                    }
                }
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                }
            })?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                release: Some(release_tx),
                worker: Some(worker),
            }),
            result => {
                drop(release_tx);
                let _ = worker.join();
                match result {
                    Ok(Err(err)) => Err(err),
                    _ => Err(io::Error::other("配置锁线程意外退出").into()),
                }
            }
        }
    }

    pub(in crate::config) fn read_to_string(
        &mut self,
        path: &Path,
    ) -> Result<String, ConfigWriteError> {
        Ok(read_config(path)?)
    }
}

impl Drop for ConfigLock {
    fn drop(&mut self) {
        // 关闭通道通知原线程释放，并等待句柄关闭后再返回。
        self.release.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct MutexOwner(OwnedHandle);

impl MutexOwner {
    fn acquire(name: &str) -> Result<Self, ConfigWriteError> {
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: 名称以 NUL 结尾且在调用期间有效；不继承句柄。
        let raw = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: CreateMutexW 返回的有效句柄在这里转移唯一所有权。
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        // SAFETY: 句柄有效；零超时保持原有的非阻塞行为。
        match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            WAIT_TIMEOUT => Err(ConfigWriteError::Busy),
            _ => Err(io::Error::last_os_error().into()),
        }
    }
}

impl Drop for MutexOwner {
    fn drop(&mut self) {
        // SAFETY: 此对象始终在获取互斥量的专用线程内创建并销毁。
        unsafe {
            ReleaseMutex(self.0.as_raw_handle());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn path_aliases_share_mutex_and_different_paths_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Config.toml");
        fs::write(&path, "config").unwrap();
        let name = mutex_name(&path).unwrap();
        assert_eq!(
            name,
            mutex_name(&dir.path().join(".\\config.toml")).unwrap()
        );
        assert_ne!(name, mutex_name(&dir.path().join("other.toml")).unwrap());
        assert!(name.starts_with("Global\\cloud139-config-"));
        assert!(name.len() < 260);
    }

    #[test]
    fn mutex_can_be_dropped_on_another_thread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let lock = ConfigLock::acquire(&path).unwrap();
        assert!(matches!(
            ConfigLock::acquire(&path),
            Err(ConfigWriteError::Busy)
        ));
        thread::spawn(move || drop(lock)).join().unwrap();
        assert!(ConfigLock::acquire(&path).is_ok());
        assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
    }
}
