//! 目录上传和同步共用的本地遍历。
use crate::error::ClientError;
use crate::models::sync_item::{FileEntry, SyncEntryKind};
use crate::utils::path::safe_local;
use crate::utils::path_filter::is_excluded;
use anyhow::{Result, anyhow};
use glob::Pattern;
use std::{fs, path::Path, time::UNIX_EPOCH};

pub(super) struct LocalSource {
    pub(super) single_file: bool,
    pub(super) items: Vec<FileEntry>,
}

pub(super) fn scan_source(
    root: &Path,
    recursive: bool,
    patterns: &[Pattern],
) -> Result<LocalSource> {
    scan_source_with(root, recursive, patterns, |_, _, _| {})
}

pub(super) fn scan_source_with(
    root: &Path,
    recursive: bool,
    patterns: &[Pattern],
    mut visit: impl FnMut(&Path, String, fs::Metadata),
) -> Result<LocalSource> {
    safe_local(root)?;
    let metadata =
        fs::symlink_metadata(root).map_err(|err| ClientError::local_io("本地源路径", root, err))?;
    let items = if metadata.is_file() {
        let name = root
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| anyhow!("无法读取文件名: {}", crate::display_native_path(root)))?;
        if is_excluded(name, patterns) {
            Vec::new()
        } else {
            visit(root, name.to_owned(), metadata.clone());
            vec![local_entry(name.to_owned(), &metadata)]
        }
    } else {
        scan_directory(root, recursive, patterns, |name, meta, excluded| {
            if !excluded && meta.is_file() {
                visit(&root.join(&name), name, meta);
            }
        })?
    };
    Ok(LocalSource {
        single_file: metadata.is_file(),
        items,
    })
}

/// 返回按相对路径排序的条目。回调同时接收被排除的路径及其元数据。
pub(super) fn scan_directory(
    root: &Path,
    recursive: bool,
    patterns: &[Pattern],
    mut visit: impl FnMut(String, fs::Metadata, bool),
) -> Result<Vec<FileEntry>> {
    let mut items = Vec::new();
    scan_local_dir(root, root, recursive, patterns, &mut items, &mut visit)?;
    items.sort_by(|left, right| left.rel_path.cmp(&right.rel_path));
    Ok(items)
}

fn scan_local_dir(
    root: &Path,
    dir: &Path,
    recursive: bool,
    patterns: &[Pattern],
    items: &mut Vec<FileEntry>,
    visit: &mut impl FnMut(String, fs::Metadata, bool),
) -> Result<bool> {
    let mut empty = true;
    let scan_error = |err| ClientError::local_io("本地目录", dir, err);
    for entry in fs::read_dir(dir).map_err(scan_error)? {
        empty = false;
        let path = entry.map_err(scan_error)?.path();
        let rel_path = path
            .strip_prefix(root)?
            .components()
            .map(|part| part.as_os_str().to_str())
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| anyhow!("无法读取文件名: {}", crate::display_native_path(&path)))?
            .join("/");
        let metadata = fs::symlink_metadata(&path)
            .map_err(|err| ClientError::local_io("本地路径", &path, err))?;
        let excluded = is_excluded(&rel_path, patterns) || (metadata.is_dir() && !recursive);
        if excluded {
            visit(rel_path, metadata, true);
            continue;
        }
        if metadata.is_dir() {
            let before = items.len();
            let empty = scan_local_dir(root, &path, recursive, patterns, items, visit)?;
            if empty || items.len() > before {
                items.push(local_entry(rel_path.clone(), &metadata));
            }
        } else if metadata.is_file() {
            items.push(local_entry(rel_path.clone(), &metadata));
        } else {
            anyhow::bail!(
                "不支持的本地文件类型或符号链接: {}",
                crate::display_native_path(&path)
            );
        }
        visit(rel_path, metadata, false);
    }
    Ok(empty)
}

fn local_entry(rel_path: String, metadata: &fs::Metadata) -> FileEntry {
    FileEntry {
        rel_path,
        size: if metadata.is_file() {
            metadata.len()
        } else {
            0
        },
        mtime: metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64),
        kind: if metadata.is_dir() {
            SyncEntryKind::Directory
        } else {
            SyncEntryKind::File
        },
    }
}
