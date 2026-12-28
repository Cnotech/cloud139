//! 保留完整源清单及原扫描证据，把暂缓项隔离在传输并发窗口之外。
use super::{LocalStamp, SyncAction, SyncFailure, local::LocalSyncScan, paths::rel_to_local};
use crate::{
    ClientError, ClientErrorDetail, ClientErrorKind,
    models::sync_item::{FileEntry, SyncEntryKind},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Default)]
pub(super) struct Checks {
    files: std::sync::Arc<BTreeMap<String, (PathBuf, LocalStamp, bool)>>,
    pub faults: BTreeMap<String, SyncFailure>,
    pub age: u32,
    pub wait: u32,
}

impl Checks {
    pub(super) fn new(age: u32, wait: u32) -> Self {
        Self {
            age,
            wait,
            ..Self::default()
        }
    }
    pub(super) fn uploads(&mut self, root: &Path, items: &[FileEntry]) {
        for entry in items.iter().filter(|f| f.kind == SyncEntryKind::File) {
            let path = rel_to_local(root, &entry.rel_path);
            let result = path
                .symlink_metadata()
                .map_err(ClientError::from)
                .and_then(|meta| LocalStamp::from_metadata(&meta))
                .and_then(|stamp| {
                    if stamp.size_matches(entry.size) {
                        Ok(stamp)
                    } else {
                        Err(ClientError::new(ClientErrorDetail::FileChanging))
                    }
                });
            self.register(&entry.rel_path, path, result, false);
        }
    }

    pub(super) fn register(
        &mut self,
        key: &str,
        path: PathBuf,
        stamp: Result<LocalStamp, ClientError>,
        replace: bool,
    ) {
        match stamp {
            Ok(stamp) => {
                std::sync::Arc::make_mut(&mut self.files)
                    .insert(key.to_owned(), (path, stamp, replace));
            }
            Err(e) => self.record(key, e, 0),
        }
    }
    fn record(&mut self, key: &str, error: ClientError, retries: u32) {
        self.faults.insert(
            key.into(),
            SyncFailure {
                kind: error.kind(),
                path: key.into(),
                error: error.to_string(),
                retries,
            },
        );
    }
    pub(super) fn confirm(&self, key: &str) -> Result<(), ClientError> {
        if let Some((path, stamp, replace)) = self.files.get(key) {
            stamp.confirm(path, *replace)?;
        }
        Ok(())
    }
    pub(super) fn check(
        &mut self,
        action: &SyncAction,
        local: Option<&mut LocalSyncScan>,
        dry: bool,
        retry: bool,
    ) -> bool {
        if !matches!(
            action,
            SyncAction::Upload { .. } | SyncAction::Skip { .. } | SyncAction::Download { .. }
        ) {
            return true;
        }
        let key = action.relative_path();
        let Some((path, expected, replace)) = self.files.get(key) else {
            return !self.faults.contains_key(key);
        };
        let count = self
            .faults
            .get(key)
            .map_or(0, |f| f.retries.saturating_add(u32::from(retry)));
        let result = LocalStamp::inspect(path, *replace, self.age).and_then(|current| {
            if &current != expected {
                if *replace {
                    return Err(ClientError::entry_changed("下载目标版本已变化，需重新扫描"));
                }
                return Err(ClientError::new(ClientErrorDetail::FileChanging));
            }
            if *replace
                && !dry
                && let Some(local) = local
            {
                local.snapshot_download(key, path, &current)?;
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                self.faults.remove(key);
                true
            }
            Err(error) => {
                self.record(key, error, count);
                false
            }
        }
    }
    pub(super) fn retryable(&self, key: &str) -> bool {
        self.faults.get(key).is_some_and(|f| {
            matches!(
                f.kind,
                ClientErrorKind::FileBusy | ClientErrorKind::FileUnstable
            )
        })
    }
}
