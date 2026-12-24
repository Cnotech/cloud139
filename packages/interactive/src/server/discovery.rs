use crate::paths::Paths;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    time::{sleep, timeout},
};

#[derive(Serialize, Deserialize)]
pub(crate) struct Record {
    pub instance: String,
    pub address: String,
    pub token: String,
    pub pid: u32,
}

fn lock(paths: &Paths, name: &str) -> Result<Option<File>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(paths.runtime.join(name))?;
    match fs2::FileExt::try_lock_exclusive(&file) {
        Ok(()) => Ok(Some(file)),
        Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(super) struct Owner {
    file: PathBuf,
    _lock: File,
    published: bool,
}
impl Owner {
    pub fn acquire(paths: &Paths) -> Result<Self> {
        let guard = lock(paths, "instance.lock")?
            .context("此配置已被后台服务占用，请直接运行 cloud139 interactive")?;
        let file = paths.runtime.join("discovery.json");
        // 异常退出可能留下旧令牌。仅新锁持有者能清理它，发布前让发现端等待。
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        Ok(Self {
            file,
            _lock: guard,
            published: false,
        })
    }

    pub fn publish(&mut self, record: &Record) -> Result<()> {
        let file = tempfile::NamedTempFile::new_in(self.file.parent().unwrap())?;
        serde_json::to_writer(file.as_file(), record)?;
        file.as_file().sync_all()?;
        file.persist(&self.file)?;
        self.published = true;
        Ok(())
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        if self.published {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

fn discover(paths: &Paths) -> Result<Option<Record>> {
    if lock(paths, "instance.lock")?.is_some() {
        return Ok(None);
    }
    let file = paths.runtime.join("discovery.json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(meta) = file.symlink_metadata() {
            ensure!(
                meta.is_file() && meta.mode() & 0o077 == 0,
                "发现文件权限不安全"
            );
        }
    }
    let bytes = std::fs::read(file).context("服务已占用配置，尚未发布连接信息")?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

pub(crate) async fn automatic(paths: &Paths, log: Option<&std::path::Path>) -> Result<Record> {
    let _startup = loop {
        if let Some(file) = lock(paths, "startup.lock")? {
            break file;
        }
        sleep(Duration::from_millis(50)).await;
    };
    // 显式 --server 不经过启动锁，可能正持有实例锁初始化数据库。
    // 客户端的连接超时覆盖整个发现过程，绝不强行接管已有实例。
    loop {
        match discover(paths) {
            Ok(Some(record)) => return Ok(record),
            Ok(None) => break,
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound) =>
            {
                sleep(Duration::from_millis(50)).await;
            }
            Err(e) => return Err(e),
        }
    }
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("interactive")
        .arg("--server")
        .arg("--config")
        .arg(&paths.config)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(log) = log {
        cmd.env("CLOUD139_PARENT_LOG", std::path::absolute(log)?);
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        // fork 与 exec 之间仅调用异步信号安全的 setsid。
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    Err(std::io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
    }
    let mut child = cmd.spawn().context("无法启动后台服务")?;
    let mut line = String::new();
    let ready = timeout(
        Duration::from_secs(10),
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line),
    )
    .await;
    if !matches!(ready,Ok(Ok(n)) if n>0) {
        if let Ok(Some(record)) = discover(paths) {
            return Ok(record);
        }
        bail!("后台服务未能就绪，请检查状态目录权限或使用 interactive --server 查看原因");
    }
    let record = discover(paths)?.context("未发现就绪的后台服务")?;
    ensure!(Some(record.pid) == child.id(), "服务实例发生变化，请重试");
    // 客户端存活时回收已退出的子进程；客户端退出不会终止仍在运行的服务。
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn clients_wait_for_explicit_owner_to_publish_over_stale_record() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = Paths {
            runtime: dir.path().into(),
            data: dir.path().into(),
            config: dir.path().join("test"),
        };
        std::fs::write(paths.runtime.join("discovery.json"), b"stale")?;
        let mut owner = Owner::acquire(&paths)?;
        let publish = async {
            sleep(Duration::from_millis(75)).await;
            owner.publish(&Record {
                instance: "current".into(),
                address: "127.0.0.1:1234".into(),
                token: "private".into(),
                pid: 3,
            })
        };
        let results = timeout(Duration::from_secs(3), async {
            tokio::try_join!(automatic(&paths, None), automatic(&paths, None), publish)
        })
        .await??;
        assert_eq!(results.0.instance, "current");
        assert_eq!(results.1.instance, "current");
        Ok(())
    }

    #[test]
    fn only_owner_publishes_and_stale_record_is_ignored() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = Paths {
            runtime: dir.path().into(),
            data: dir.path().into(),
            config: dir.path().join("test"),
        };
        let mut owner = Owner::acquire(&paths)?;
        assert!(Owner::acquire(&paths).is_err());
        let record = Record {
            instance: "one".into(),
            address: "127.0.0.1:1234".into(),
            token: "private".into(),
            pid: 1,
        };
        owner.publish(&record)?;
        assert_eq!(discover(&paths)?.unwrap().instance, "one");
        drop(owner);
        std::fs::write(paths.runtime.join("discovery.json"), b"stale")?;
        assert!(discover(&paths)?.is_none());
        Ok(())
    }
}
