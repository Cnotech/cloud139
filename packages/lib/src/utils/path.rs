use crate::error::{ClientError, invalid};
use std::path::{Path, PathBuf};

/// 将逐级文件系统检查放到阻塞线程池。
pub(crate) async fn check_local_path(path: &Path) -> Result<(), ClientError> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || safe_local(&path))
        .await
        .map_err(ClientError::background)?
}

/// 检查路径中每个已存在的部分（含调用方指定的父目录），发现符号链接即拒绝。
pub(crate) fn safe_local(path: &Path) -> Result<(), ClientError> {
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()?.join(path)
    };
    #[cfg(target_os = "macos")]
    let absolute = {
        let mut resolved = absolute.clone();
        for alias in ["/var", "/tmp", "/etc"] {
            if let Ok(rest) = absolute.strip_prefix(alias) {
                resolved = std::fs::canonicalize(alias)?.join(rest);
                break;
            }
        }
        resolved
    };
    let mut current = PathBuf::new();
    let mut components = absolute.components().peekable();
    while let Some(component) = components.next() {
        if component == std::path::Component::ParentDir {
            return Err(invalid("本地路径不允许 .."));
        }
        current.push(component);
        // Windows 驱动器与 UNC 前缀需要连同根分隔符一起查询。
        if matches!(component, std::path::Component::Prefix(_)) {
            continue;
        }
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(invalid(format!("拒绝符号链接: {}", current.display())));
            }
            Ok(meta) if !meta.is_dir() && components.peek().is_some() => {
                return Err(invalid(format!(
                    "本地父路径 {} 不是目录",
                    current.display()
                )));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(ClientError::local_io("本地路径", &current, e)),
        }
    }
    Ok(())
}

pub(crate) fn local_parent_directory(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

pub(crate) fn check_destination_collisions<'a>(
    destination_root: &Path,
    paths: impl IntoIterator<Item = (&'a Path, bool)>,
) -> anyhow::Result<()> {
    let mut paths = paths.into_iter().peekable();
    if paths.peek().is_none() {
        return Ok(());
    }
    let mut parent = destination_root;
    loop {
        match std::fs::metadata(parent) {
            Ok(metadata) if metadata.is_dir() => break,
            Ok(_) => {
                return Err(
                    invalid(format!("本地目标 {} 已存在且为文件", parent.display())).into(),
                );
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                parent = local_parent_directory(parent)
            }
            Err(error) => return Err(error.into()),
        }
    }
    // 按目标文件系统本身的大小写和 Unicode 文件名规则检查冲突。
    let probe = tempfile::tempdir_in(parent)?;
    for (relative, folder) in paths {
        let path = probe.path().join(relative);
        let result = if folder {
            std::fs::create_dir(path)
        } else {
            std::fs::File::create_new(path).map(drop)
        };
        if let Err(error) = result {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                return Err(invalid(format!(
                    "多个远程条目映射到同一本地路径: {}",
                    destination_root.join(relative).display()
                ))
                .into());
            }
            return Err(error.into());
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn canonical_windows_path_checks_root_and_children() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let canonical = root.path().canonicalize()?;
        safe_local(&canonical.join("新文件.txt"))?;

        let existing = canonical.join("已有文件.txt");
        std::fs::write(&existing, b"fixture")?;
        safe_local(&existing)?;
        assert!(safe_local(&existing.join("子项目.txt")).is_err());
        Ok(())
    }
}
