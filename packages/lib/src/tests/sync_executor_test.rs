use crate::models::sync_item::{ChangeKind, SyncAction, SyncTarget};
use crate::services::sync::SyncOutcome;
use crate::services::sync::scan::CloudSyncScan;

#[test]
fn preview_summary_counts_transfer_delete_and_skip() {
    let actions = [
        SyncAction::CreateDir {
            rel_path: "empty".to_string(),
            target: SyncTarget::Cloud,
            target_abs: "/remote/empty".to_string(),
        },
        SyncAction::Upload {
            rel_path: "new.txt".to_string(),
            local_abs: std::path::PathBuf::from("local/new.txt"),
            remote_abs: "/remote/new.txt".to_string(),
            size: 5,
            change: ChangeKind::New,
            replace_directory_id: None,
        },
        SyncAction::Delete {
            rel_path: "old.txt".to_string(),
            target: SyncTarget::Cloud,
            target_abs: "/remote/old.txt".to_string(),
        },
        SyncAction::Skip {
            rel_path: "same.txt".to_string(),
        },
    ];

    let mut result = SyncOutcome::default();
    let scan = CloudSyncScan::default();
    for action in &actions {
        match action {
            SyncAction::Delete { rel_path, .. } => result.record_delete(rel_path, true),
            SyncAction::Skip { .. } => result.skipped += 1,
            _ => result.record_action(action, &scan),
        }
    }
    assert_eq!(
        (
            result.transferred(),
            result.skipped,
            result.deleted,
            result.created_dirs,
            result.failed(),
            result.bytes
        ),
        (1, 1, 1, 1, 0, 5)
    );
    assert!(result.changes.is_empty());
}
