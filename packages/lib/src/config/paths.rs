use super::file::canonicalize;
use std::io;
use std::path::{Component, Path, PathBuf};

const CONFIG_FILE: &str = "cloud139rc.toml";

pub(super) fn candidates() -> io::Result<Vec<PathBuf>> {
    let mut paths = vec![std::path::absolute(CONFIG_FILE)?];
    if let Some(base) = directories::BaseDirs::new() {
        paths.push(base.home_dir().join(".config/cloud139").join(CONFIG_FILE));
    }
    Ok(paths)
}

pub(super) fn normalize(path: &Path) -> io::Result<PathBuf> {
    let mut ancestor = path;
    let mut suffix = Vec::new();
    loop {
        match canonicalize(ancestor) {
            Ok(mut resolved) => {
                if !suffix.is_empty() && !resolved.metadata()?.is_dir() {
                    return Err(io::Error::from(io::ErrorKind::NotADirectory));
                }
                for component in suffix.into_iter().rev().flat_map(Path::components) {
                    match component {
                        Component::ParentDir => {
                            resolved.pop();
                        }
                        Component::Normal(part) => resolved.push(part),
                        _ => {}
                    }
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // 损坏的链接已经存在，不能当成缺失的候选路径处理。
                match ancestor.symlink_metadata() {
                    Ok(metadata) if path_alias(&metadata) => {
                        return Err(io::Error::other("无法解析配置路径"));
                    }
                    // 原子创建可能恰好发生在 canonicalize 和 metadata 之间。
                    Ok(_) => {}
                    Err(metadata_error) if metadata_error.kind() == io::ErrorKind::NotFound => {}
                    Err(metadata_error) => return Err(metadata_error),
                }
                let Some(parent) = ancestor
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                else {
                    return Err(error);
                };
                let suffix_part = ancestor.strip_prefix(parent).map_err(io::Error::other)?;
                suffix.push(suffix_part);
                ancestor = parent;
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(unix)]
fn path_alias(metadata: &std::fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

#[cfg(windows)]
fn path_alias(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}
