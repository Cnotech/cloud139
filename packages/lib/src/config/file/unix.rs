use std::fs::{File, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use tempfile::NamedTempFile;

pub(super) fn restrict_permissions(file: &File) -> io::Result<()> {
    file.set_permissions(Permissions::from_mode(0o600))
}

pub(super) fn persist(
    temp: NamedTempFile,
    path: &Path,
    parent: &Path,
    overwrite: bool,
) -> io::Result<()> {
    if overwrite {
        temp.persist(path).map_err(|err| err.error)?;
    } else {
        temp.persist_noclobber(path).map_err(|err| err.error)?;
    }
    #[cfg(test)]
    if FAIL_NEXT_DIRECTORY_SYNC.with(|fail| fail.replace(false)) {
        return Err(io::Error::other("模拟目录同步失败"));
    }
    // 同步目录，保证重命名的目录项也被持久化。
    File::open(parent)?.sync_all()
}

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_DIRECTORY_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(in crate::config) fn fail_next_directory_sync_for_test() {
    FAIL_NEXT_DIRECTORY_SYNC.with(|fail| fail.set(true));
}
