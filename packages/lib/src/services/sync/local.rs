//! 同步源路径校验和本地目标快照。
use crate::error::ClientError;
use crate::models::sync_item::{FileEntry, SyncEntryKind};
use crate::services::local_scan::{scan_directory, scan_source_with};
use crate::utils::{
    path::{check_destination_collisions, local_parent_directory, safe_local},
    path_filter::path_and_ancestors,
    remote_path,
};
use anyhow::{Result, anyhow};
use glob::Pattern;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

pub(super) fn scan_local_source(
    path: PathBuf,
    recursive: bool,
    patterns: &[Pattern],
    delete: bool,
    checks: &mut super::readiness::Checks,
) -> Result<(PathBuf, Vec<FileEntry>), ClientError> {
    let scan = scan_source_with(&path, recursive, patterns, |local, key, metadata| {
        checks.register(
            &key,
            local.to_owned(),
            super::LocalStamp::from_path(local, &metadata),
            false,
        );
    })
    .map_err(ClientError::from_anyhow)?;
    if scan.single_file && delete {
        return Err(ClientError::new(
            crate::ClientErrorDetail::DeleteRequiresDirectory,
        ));
    }
    let root = if scan.single_file {
        local_parent_directory(&path).to_owned()
    } else {
        path
    };
    for entry in &scan.items {
        remote_path::validate_relative_path(&entry.rel_path)?;
    }
    Ok((root, scan.items))
}

#[derive(Default)]
pub(super) struct LocalSyncScan {
    pub(super) items: Vec<FileEntry>,
    pub(super) protected: BTreeSet<String>,
    paths: BTreeMap<String, fs::Metadata>,
    versions: BTreeMap<String, crate::download::FileVersion>,
}

impl LocalSyncScan {
    pub(super) fn register_downloads(
        &self,
        actions: &[crate::sync::SyncAction],
        checks: &mut super::readiness::Checks,
    ) {
        for action in actions {
            if let crate::sync::SyncAction::Download {
                rel_path,
                local_abs,
                ..
            } = action
                && let Some(meta) = self.paths.get(rel_path)
            {
                checks.register(
                    rel_path,
                    local_abs.clone(),
                    super::LocalStamp::from_path(local_abs, meta),
                    true,
                );
            }
        }
    }

    pub(super) fn snapshot_download(
        &mut self,
        key: &str,
        path: &Path,
        stamp: &super::LocalStamp,
    ) -> Result<(), ClientError> {
        if !self.versions.contains_key(key) {
            let version = crate::download::FileVersion::capture(path)?;
            stamp.confirm(path, true)?;
            self.versions.insert(key.into(), version);
        }
        Ok(())
    }

    pub(super) fn download_conflict(&self, path: &str) -> crate::download::DownloadConflict<'_> {
        use crate::download::DownloadConflict;
        self.versions.get(path).map_or(
            DownloadConflict::Reject,
            DownloadConflict::ReplaceIfUnchanged,
        )
    }

    pub(super) fn contains_file(&self, rel_path: &str) -> bool {
        self.paths.get(rel_path).is_some_and(fs::Metadata::is_file)
    }

    pub(super) async fn confirm(&self, rel_path: &str, path: &Path) -> Result<fs::Metadata> {
        crate::utils::path::check_local_path(path).await?;
        let original = self
            .paths
            .get(rel_path)
            .ok_or_else(|| anyhow!("本地扫描未记录待删除条目"))?;
        let current = tokio::fs::symlink_metadata(path).await?;
        anyhow::ensure!(
            same_local_object(original, &current),
            crate::ClientError::entry_changed(format!(
                "本地条目在扫描后已变更: {}",
                crate::display_native_path(path)
            ))
        );
        Ok(current)
    }

    pub(super) fn validate_destinations(&self, source: &[FileEntry], root: &Path) -> Result<()> {
        if source.is_empty() {
            return Ok(());
        }
        let mut paths: BTreeMap<&str, bool> = self
            .paths
            .iter()
            .map(|(path, metadata)| (path.as_str(), metadata.is_dir()))
            .collect();
        for entry in source {
            let folder = entry.kind == SyncEntryKind::Directory;
            paths
                .entry(&entry.rel_path)
                .and_modify(|is_dir| *is_dir |= folder)
                .or_insert(folder);
        }
        check_destination_collisions(
            root,
            paths
                .into_iter()
                .map(|(path, folder)| (Path::new(path), folder)),
        )
    }
}

fn same_local_object(original: &fs::Metadata, current: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (original.dev(), original.ino()) != (current.dev(), current.ino()) {
            return false;
        }
    }
    #[cfg(not(unix))]
    if original.created().ok() != current.created().ok() {
        return false;
    }
    original.is_dir() && current.is_dir()
        || original.is_file()
            && current.is_file()
            && original.len() == current.len()
            && original.modified().ok() == current.modified().ok()
}

pub(super) fn scan_local_target(
    root: &Path,
    recursive: bool,
    patterns: &[Pattern],
) -> Result<LocalSyncScan> {
    safe_local(root)?;
    match fs::symlink_metadata(root) {
        Ok(metadata) if metadata.is_dir() => {
            let mut scan = LocalSyncScan::default();
            scan.items = scan_directory(root, recursive, patterns, |path, metadata, excluded| {
                if excluded {
                    scan.protected
                        .extend(path_and_ancestors(&path).map(str::to_owned));
                }
                scan.paths.insert(path, metadata);
            })?;
            Ok(scan)
        }
        Ok(_) => Err(anyhow!(
            "本地同步目标必须是目录: {}",
            crate::display_native_path(root)
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(LocalSyncScan::default()),
        Err(error) => Err(ClientError::local_io("本地目标路径", root, error).into()),
    }
}
