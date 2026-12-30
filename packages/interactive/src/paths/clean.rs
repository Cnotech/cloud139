//! 离线恢复只依赖路径约定和操作系统锁。禁止在这里初始化服务、解析配置或打开任务库。
use super::{instance_key, state_root};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File, Metadata},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Instances,
    Current,
    User,
}

#[derive(Default)]
pub struct Scan {
    pub items: Vec<Item>,
    pub errors: Vec<String>,
}

pub struct Item {
    path: PathBuf,
    kind: Kind,
    stamp: Stamp,
    state: Option<PathBuf>,
    pub size: Option<u64>,
    pub blocked: Option<String>,
}

#[derive(PartialEq, Eq)]
struct Stamp {
    canonical: PathBuf,
    modified: Option<SystemTime>,
    length: u64,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
    #[cfg(windows)]
    created: SystemTime,
    #[cfg(windows)]
    identity: (u64, u128),
}

#[cfg(windows)]
fn windows_identity(path: &Path) -> Result<(u64, u128)> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,
        FILE_READ_ATTRIBUTES, FileIdInfo, GetFileInformationByHandleEx,
    };
    // 配置文件和实例目录都只查询身份，不读取内容，也不跟随重解析点。
    let file = File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut info = FILE_ID_INFO::default();
    // SAFETY: 句柄在查询期间有效，输出缓冲区的类型和大小均与 FileIdInfo 对应。
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let id = u128::from_le_bytes(info.FileId.Identifier);
    ensure!(id != 0, "无法确认清理目标的文件身份");
    Ok((info.VolumeSerialNumber, id))
}

fn direct(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.file_type().is_symlink()
}

fn metadata(path: &Path) -> Result<Option<Metadata>> {
    match path.symlink_metadata() {
        Ok(m) => {
            ensure!(direct(&m), "为保护链接目标，已跳过链接或重解析点");
            Ok(Some(m))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn stamp(path: &Path, kind: Kind) -> Result<Option<Stamp>> {
    let parents = match kind {
        Kind::Instances => 1,
        Kind::Current => 0,
        Kind::User => 2,
    };
    for parent in path.ancestors().skip(1).take(parents) {
        metadata(parent)?;
    }
    let Some(m) = metadata(path)? else {
        return Ok(None);
    };
    ensure!(
        if kind == Kind::Instances {
            m.is_dir()
        } else {
            m.is_file()
        },
        "文件类型不符"
    );
    Ok(Some(Stamp {
        canonical: path.canonicalize()?,
        modified: m.modified().ok(),
        length: m.len(),
        #[cfg(unix)]
        identity: {
            use std::os::unix::fs::MetadataExt;
            (m.dev(), m.ino(), m.ctime(), m.ctime_nsec())
        },
        #[cfg(windows)]
        created: m.created()?,
        #[cfg(windows)]
        identity: windows_identity(path)?,
    }))
}

fn directory_size(path: &Path) -> Option<u64> {
    let mut dirs = vec![path.to_owned()];
    let mut bytes = 0u64;
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).ok()? {
            let entry = entry.ok()?;
            let m = entry.path().symlink_metadata().ok()?;
            if !direct(&m) {
                continue;
            }
            if m.is_dir() {
                dirs.push(entry.path());
            } else {
                bytes = bytes.checked_add(m.len())?;
            }
        }
    }
    Some(bytes)
}

// 只探测已有的锁，不创建启动目录、锁文件或读取服务发现记录。
fn lock_instance(dir: &Path, locks: &mut Vec<File>) -> Result<()> {
    let Some(m) = metadata(dir)? else {
        return Ok(());
    };
    ensure!(m.is_dir(), "实例路径不是目录");
    for name in ["startup.lock", "instance.lock"] {
        let path = dir.join(name);
        if let Some(m) = metadata(&path)? {
            ensure!(m.is_file(), "实例锁类型异常");
            let file = File::open(&path)?;
            fs2::FileExt::try_lock_exclusive(&file).context("实例使用中，请先停止后台服务")?;
            locks.push(file);
        }
    }
    Ok(())
}

impl Item {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }

    fn guard(&self) -> Result<Vec<File>> {
        let mut locks = Vec::new();
        if self.kind == Kind::Instances {
            for entry in fs::read_dir(&self.path)? {
                let entry = entry?;
                let key = entry.file_name();
                let key = key.to_string_lossy();
                ensure!(
                    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()),
                    "实例目录含未知条目，请先核实"
                );
                lock_instance(&entry.path(), &mut locks)?;
            }
        } else {
            if let Some(state) = &self.state {
                metadata(state.parent().context("缺少状态目录")?)?;
                metadata(state)?;
                lock_instance(&state.join(instance_key(&self.stamp.canonical)), &mut locks)?;
            }
            #[cfg(unix)]
            {
                let file = File::open(&self.path)?;
                fs2::FileExt::try_lock_exclusive(&file).context("配置文件使用中")?;
                locks.push(file);
            }
        }
        Ok(locks)
    }

    /// 仅允许删除发现时已展示的同一对象。持有实例锁直到删除结束。
    pub fn remove(&self) -> Result<()> {
        ensure!(self.blocked.is_none(), "此项不可清理");
        let check = || -> Result<()> {
            ensure!(
                stamp(&self.path, self.kind)?.as_ref() == Some(&self.stamp),
                "路径或文件已变化，请重新检查"
            );
            Ok(())
        };
        check()?;
        let _locks = self.guard()?;
        check()?;
        if self.kind == Kind::Instances {
            fs::remove_dir_all(&self.path)?;
        } else {
            fs::remove_file(&self.path)?;
        }
        Ok(())
    }
}

impl Scan {
    fn add(&mut self, kind: Kind, path: PathBuf, state: Option<PathBuf>) {
        let stamp = match stamp(&path, kind) {
            Ok(Some(s)) => s,
            Ok(None) => return,
            Err(e) => {
                self.errors
                    .push(format!("{} · {e}", cloud139::display_native_path(&path)));
                return;
            }
        };
        if self
            .items
            .iter()
            .any(|i| i.stamp.canonical == stamp.canonical)
        {
            return;
        }
        let mut item = Item {
            path,
            kind,
            state,
            size: Some(stamp.length),
            stamp,
            blocked: None,
        };
        item.blocked = item.guard().err().map(|e| e.to_string());
        if kind == Kind::Instances {
            item.size = directory_size(&item.path);
            if item.blocked.is_none()
                && fs::read_dir(&item.path).is_ok_and(|mut d| d.next().is_none())
            {
                return;
            }
        }
        if kind != Kind::Instances
            && let Some(root) = self.items.iter_mut().find(|i| i.kind == Kind::Instances)
            && item.stamp.canonical.starts_with(&root.stamp.canonical)
        {
            root.blocked = Some("运行数据内含配置文件，请先移出".into());
        }
        self.items.push(item);
    }
}

fn config_paths() -> [(Kind, Result<PathBuf>); 2] {
    #[cfg(not(feature = "offline-tui"))]
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_owned());
    #[cfg(feature = "offline-tui")]
    let home = std::env::var_os("HOME").map(PathBuf::from);
    [
        (
            Kind::Current,
            std::env::current_dir()
                .map(|p| p.join("cloud139rc.toml"))
                .map_err(|e| anyhow::anyhow!("无法定位当前目录 · {e}")),
        ),
        (
            Kind::User,
            home.filter(|p| p.is_absolute())
                .map(|p| p.join(".config/cloud139/cloud139rc.toml"))
                .context("无法定位用户目录配置"),
        ),
    ]
}

/// 仅对内容损坏且位于清理范围内的普通配置文件提供恢复入口。
pub fn can_recover_config(store: &cloud139::ConfigStore, error: &cloud139::ConfigError) -> bool {
    use cloud139::ConfigError;
    match error {
        ConfigError::TomlDe(_) => {}
        ConfigError::Io(e)
            if e.get_ref()
                .is_some_and(|cause| cause.is::<std::str::Utf8Error>()) => {}
        _ => return false,
    }
    let Ok(path) = store.path() else { return false };
    config_paths().into_iter().any(|(kind, candidate)| {
        candidate
            .ok()
            .and_then(|p| stamp(&p, kind).ok().flatten())
            .is_some_and(|file| file.canonical == path)
    })
}

/// 三个位置独立发现。即使工作目录已失效，仍可清理用户目录。
pub fn discover() -> Scan {
    let mut scan = Scan::default();
    let state = match state_root() {
        Ok(root) if root.is_absolute() => Some(root.join("instances")),
        _ => {
            scan.errors.push("无法定位应用运行数据".into());
            None
        }
    };
    if let Some(path) = &state {
        scan.add(Kind::Instances, path.clone(), None);
    }
    for (kind, path) in config_paths() {
        match path {
            Ok(path) => scan.add(kind, path, state.clone()),
            Err(error) => scan.errors.push(error.to_string()),
        }
    }
    scan
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsolete_store_and_discovery_do_not_require_loading() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("instances");
        let dir = root.join("a".repeat(64));
        fs::create_dir_all(&dir)?;
        for name in [
            "tasks.sqlite3",
            "tasks.sqlite3-wal",
            "discovery.json",
            "instance.lock",
        ] {
            fs::write(dir.join(name), b"broken")?;
        }
        let mut scan = Scan::default();
        scan.add(Kind::Instances, root.clone(), None);
        assert_eq!(scan.items[0].size, Some(24));
        assert!(!dir.join("startup.lock").exists());
        let active = super::super::try_lock(&dir, "instance.lock")?.unwrap();
        assert!(scan.items[0].remove().is_err());
        assert!(dir.join("tasks.sqlite3").exists());
        let mut busy = Scan::default();
        busy.add(Kind::Instances, root.clone(), None);
        assert!(busy.items[0].blocked.is_some());
        drop(active);
        scan.items[0].remove()?;
        assert!(!root.exists());
        Ok(())
    }

    #[test]
    fn replaced_or_missing_config_cannot_reuse_confirmation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let config = temp.path().join("cloud139rc.toml");
        fs::write(&config, b"[")?;
        let mut scan = Scan::default();
        scan.add(Kind::Current, config.clone(), None);
        scan.add(Kind::Current, config.clone(), None);
        assert_eq!(scan.items.len(), 1);
        fs::rename(&config, temp.path().join("old"))?;
        assert!(scan.items[0].remove().is_err());
        fs::write(&config, b"]")?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTimesExt;
            // 使新旧配置的大小和时间戳完全相同，仅文件身份不同。
            let original = &scan.items[0].stamp;
            let times = fs::FileTimes::new()
                .set_created(original.created)
                .set_modified(original.modified.unwrap());
            File::options()
                .write(true)
                .open(&config)?
                .set_times(times)?;
            let current = stamp(&config, Kind::Current)?.unwrap();
            assert_eq!(original.created, current.created);
            assert_eq!(original.modified, current.modified);
            assert_ne!(original.identity, current.identity);
        }
        assert!(scan.items[0].remove().is_err());
        assert_eq!(fs::read(&config)?, b"]");
        let mut fresh = Scan::default();
        fresh.add(Kind::Current, config.clone(), None);
        fresh.items[0].remove()?;
        assert!(!config.exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn linked_data_and_config_are_never_followed() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let data = temp.path().join("important");
        fs::write(&data, b"private")?;
        let mut scan = Scan::default();
        for (kind, name, target) in [
            (Kind::Current, "cloud139rc.toml", data.as_path()),
            (Kind::Instances, "instances", temp.path()),
        ] {
            let path = temp.path().join(name);
            std::os::unix::fs::symlink(target, &path)?;
            scan.add(kind, path, None);
        }
        assert!(scan.items.is_empty());
        assert_eq!(scan.errors.len(), 2);
        assert_eq!(fs::read(data)?, b"private");
        Ok(())
    }
}
