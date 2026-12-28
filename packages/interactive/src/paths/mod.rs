use anyhow::{Context, Result, bail, ensure};
#[cfg(not(feature = "offline-tui"))]
use directories::BaseDirs;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Component, Path, PathBuf},
};

pub mod clean;
#[cfg(windows)]
mod windows;

pub(crate) struct Paths {
    pub config: PathBuf,
    pub instance: PathBuf,
}

impl Paths {
    pub fn new(config: Option<PathBuf>) -> Result<Self> {
        #[cfg(feature = "offline-tui")]
        let config = Some(config.unwrap_or_else(|| PathBuf::from("cloud139rc.toml")));
        let store = config.map(cloud139::ConfigStore::new).unwrap_or_default();
        let config = store.path()?.to_owned();
        let key = instance_key(&config);
        let root = state_root()?;
        Self::prepare(&root, config, &key)
    }

    fn prepare(root: &Path, config: PathBuf, key: &str) -> Result<Self> {
        let instances = root.join("instances");
        private_dir(&instances)?;
        let instance = instances.join(key);
        private_dir(&instance)?;
        Ok(Self { config, instance })
    }

    pub fn guard(&self, logs: impl IntoIterator<Item = PathBuf>) -> Result<Guard> {
        let instances = self.instance.parent().unwrap();
        let root = instances.parent().unwrap();
        let mut protected = vec![
            self.config.clone(),
            // 保护整个应用状态目录，包括其他实例和未使用的状态文件。
            root.to_owned(),
            // 对直接可读的文件另做文件身份比较，避免硬链接绕过目录检查。
            self.instance.join("discovery.json"),
            self.instance.join("tasks.sqlite3"),
            self.instance.join("tasks.sqlite3-wal"),
            self.instance.join("tasks.sqlite3-shm"),
        ];
        for path in logs {
            protected.push(path.canonicalize()?);
        }
        Guard::new(protected)
    }
}

pub(crate) fn try_lock(dir: &Path, name: &str) -> Result<Option<File>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(name))?;
    match fs2::FileExt::try_lock_exclusive(&file) {
        Ok(()) => Ok(Some(file)),
        Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn private_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let meta = dir.symlink_metadata()?;
        // 只比较当前进程的有效用户，不更改调用者已有目录的权限。
        ensure!(
            meta.is_dir() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
            "服务目录权限不安全，请限制为当前用户"
        );
    }
    #[cfg(windows)]
    {
        fs::create_dir_all(dir)?;
        use std::os::windows::fs::MetadataExt;
        let meta = dir.symlink_metadata()?;
        ensure!(
            meta.is_dir() && meta.file_attributes() & 0x400 == 0,
            "服务目录不能是重解析点"
        );
        windows::restrict(dir)?;
    }
    Ok(())
}

fn identity(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    }
    #[cfg(not(windows))]
    {
        path.to_owned()
    }
}

// 未创建的下载目标按最近存在的祖先解析；不能跨过损坏的符号链接。
fn resolve(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute()
            && !path
                .components()
                .any(|part| matches!(part, Component::ParentDir)),
        "请选择不含上级跳转的绝对路径"
    );
    let mut suffix = Vec::new();
    let mut p = path;
    loop {
        match p.canonicalize() {
            Ok(mut real) => {
                real.extend(suffix.into_iter().rev());
                return Ok(real);
            }
            Err(err)
                if err.kind() == io::ErrorKind::NotFound
                    && p.symlink_metadata()
                        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound) =>
            {
                suffix.push(p.file_name().context("无法定位目录")?);
                p = p.parent().context("无法定位目录")?;
            }
            Err(err) => return Err(err.into()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Guard(Vec<(PathBuf, PathBuf)>);

impl Guard {
    pub fn new(protected: Vec<PathBuf>) -> Result<Self> {
        Ok(Self(
            protected
                .iter()
                .map(|p| {
                    resolve(p).map(|real| {
                        let normalized = identity(&real);
                        (real, normalized)
                    })
                })
                .collect::<Result<_>>()?,
        ))
    }

    pub fn check(&self, path: &Path, recursive: bool) -> Result<PathBuf> {
        let real = resolve(path)?;
        let normalized = identity(&real);
        #[cfg(windows)]
        for c in real.components() {
            if let Component::Normal(name) = c {
                let name = name.to_string_lossy();
                ensure!(
                    !name.contains(':') && !name.ends_with([' ', '.']),
                    "不支持设备名或路径别名"
                );
            }
        }
        let file = !self.0.is_empty() && real.is_file();
        for (blocked, target) in &self.0 {
            if normalized.starts_with(target)
                || recursive && target.starts_with(&normalized)
                || (file && blocked.is_file() && same_file::is_same_file(&real, blocked)?)
            {
                bail!("不能选择账号配置、后台状态、日志或包含这些文件的目录")
            }
        }
        Ok(real)
    }

    pub fn home(&self) -> Result<PathBuf> {
        #[cfg(feature = "offline-tui")]
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .context("缺少离线用户目录");
        #[cfg(not(feature = "offline-tui"))]
        BaseDirs::new()
            .map(|base| base.home_dir().to_owned())
            .context("无法确定服务主机用户目录")
    }
}

fn instance_key(config: &Path) -> String {
    hex::encode(Sha256::digest(
        identity(config).as_os_str().as_encoded_bytes(),
    ))
}

fn state_root() -> Result<PathBuf> {
    #[cfg(not(feature = "offline-tui"))]
    let root = {
        let base = BaseDirs::new().context("无法确定服务状态目录")?;
        base.state_dir()
            .unwrap_or_else(|| base.data_local_dir())
            .join("cloud139")
    };
    #[cfg(feature = "offline-tui")]
    let root =
        PathBuf::from(std::env::var_os("CLOUD139_TUI_HOME").context("离线构建要求独立状态目录")?)
            .join("cloud139");
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_creates_instances_and_protects_the_state_root() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("cloud139");
        let paths = Paths::prepare(&root, tmp.path().join("config"), "key")?;
        assert_eq!(paths.instance, root.join("instances/key"));
        assert!(paths.instance.is_dir());
        assert_eq!(fs::read_dir(&root)?.count(), 1);
        let guard = paths.guard(None)?;
        for path in [
            "instances/key/discovery.json",
            "instances/other/tasks.sqlite3",
            "other",
        ] {
            assert!(guard.check(&root.join(path), false).is_err());
        }
        assert!(guard.check(tmp.path(), true).is_err());
        assert!(guard.check(&tmp.path().join("files"), false).is_ok());
        Ok(())
    }

    #[test]
    fn protects_files_aliases_and_future_targets() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let config = dir.path().join("secret");
        fs::write(&config, b"fake")?;
        let alias = dir.path().join("alias");
        fs::hard_link(&config, &alias)?;
        let guard = Guard::new(vec![config.clone(), dir.path().join("state")])?;
        assert!(guard.check(&config, false).is_err());
        assert!(guard.check(&alias, false).is_err());
        assert!(guard.check(dir.path(), true).is_err());
        assert!(guard.check(&dir.path().join("state/db"), false).is_err());
        assert!(
            guard
                .check(&dir.path().join("other/../secret"), false)
                .is_err()
        );
        guard.check(dir.path(), false)?;
        guard.check(&dir.path().join("safe/file"), true)?;
        Ok(())
    }
}
