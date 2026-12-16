use crate::models::sync_item::{ChangeKind, SyncAction, SyncTarget};

use std::path::PathBuf;

#[test]
fn upload_exposes_source_size() {
    let action = SyncAction::Upload {
        rel_path: "docs/readme.md".to_string(),
        local_abs: PathBuf::from("/local/docs/readme.md"),
        remote_abs: "cloud:/docs/readme.md".to_string(),
        size: 100,
        change: ChangeKind::New,
        replace_directory_id: None,
    };
    assert_eq!(action.size(), Some(100));
    assert!(!action.is_conflict());
}

#[test]
fn delete_has_no_transfer_size() {
    let action = SyncAction::Delete {
        rel_path: "docs/old.txt".to_string(),
        target: SyncTarget::Cloud,
        target_abs: "cloud:/docs/old.txt".to_string(),
    };
    assert_eq!(action.size(), None);
    assert!(!action.is_conflict());
}
