use crate::models::sync_item::{
    ChangeKind, FileEntry, SyncAction, SyncDirection, SyncEntryKind, SyncTarget,
};
use crate::services::sync::diff::{SyncDiffOptions, compute_diff_for_test};

fn entry(path: &str, size: u64, mtime: i64) -> FileEntry {
    FileEntry {
        rel_path: path.to_string(),
        size,
        mtime: Some(mtime),
        kind: SyncEntryKind::File,
    }
}

fn entry_no_mtime(path: &str, size: u64) -> FileEntry {
    FileEntry {
        rel_path: path.to_string(),
        size,
        mtime: None,
        kind: SyncEntryKind::File,
    }
}

fn dir_entry(path: &str) -> FileEntry {
    FileEntry {
        rel_path: path.to_string(),
        size: 0,
        mtime: None,
        kind: SyncEntryKind::Directory,
    }
}

#[test]
fn large_uploads_keep_cloud_directory_children_until_replacement_succeeds() {
    let max = 5 * 1024 * 1024 * 1024;
    let actions = compute_diff_for_test(
        &[
            entry("movie", max + 1, 100),
            entry("limit.bin", max, 100),
            entry("unchanged", max + 1, 100),
        ],
        &[
            dir_entry("movie"),
            dir_entry("movie/sub"),
            entry("movie/sub/keep", 4, 100),
            entry("movie-extra", 4, 100),
            entry("unchanged", max + 1, 100),
        ],
        SyncDiffOptions {
            replace_directories: true,
            direction: SyncDirection::LocalToCloud,
            delete: true,
            local_root: "local".into(),
            cloud_root: "/remote".into(),
        },
    );
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, SyncAction::Upload { rel_path, .. } if rel_path == "movie"))
    );
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, SyncAction::Upload { rel_path, .. } if rel_path == "limit.bin"))
    );
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, SyncAction::Skip { rel_path } if rel_path == "unchanged"))
    );
    assert_eq!(
        actions
            .iter()
            .filter(|a| matches!(a, SyncAction::Delete { .. }))
            .count(),
        1
    );
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, SyncAction::Delete { rel_path, .. } if rel_path == "movie-extra"))
    );
    let download = compute_diff_for_test(
        &[entry("huge.bin", max + 1, 100)],
        &[],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::CloudToLocal,
            delete: false,
            local_root: "local".into(),
            cloud_root: "/remote".into(),
        },
    );
    assert!(matches!(&download[0], SyncAction::Download { .. }));
}

#[test]
fn test_compute_diff_uploads_missing_target() {
    let actions = compute_diff_for_test(
        &[entry("docs/readme.md", 10, 100)],
        &[],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert_eq!(actions.len(), 1);
    assert!(matches!(
        actions[0],
        SyncAction::Upload {
            change: ChangeKind::New,
            ..
        }
    ));
    assert_eq!(actions[0].relative_path(), "docs/readme.md");
}

#[test]
fn test_compute_diff_skips_equal_size_and_mtime_with_two_second_tolerance() {
    let actions = compute_diff_for_test(
        &[entry("same.txt", 42, 100)],
        &[entry("same.txt", 42, 101)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert_eq!(
        actions,
        vec![SyncAction::Skip {
            rel_path: "same.txt".to_string()
        }]
    );
}

#[test]
fn test_local_dir_vs_cloud_file_reports_conflict() {
    // 本地有空目录 `conflict`，云端有同名的零字节文件。
    // 两者类型冲突，默认保留目录。
    let actions = compute_diff_for_test(
        &[dir_entry("conflict")],
        &[entry("conflict", 0, 100)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert!(
        actions
            .iter()
            .any(|a| matches!(a, SyncAction::Conflict { rel_path, .. } if rel_path == "conflict")),
        "Expected Conflict action for local dir vs cloud file, got: {:?}",
        actions
    );
}

#[test]
fn local_file_vs_cloud_dir_requires_explicit_permission() {
    // 本地有零字节文件 `conflict`，云端有同名的空目录。
    // 两者类型冲突，默认保留目录。
    let actions = compute_diff_for_test(
        &[entry("conflict", 0, 100)],
        &[dir_entry("conflict")],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert!(matches!(actions.as_slice(), [SyncAction::Conflict { .. }]));
}

#[test]
fn test_existing_directory_on_both_sides_produces_skip() {
    let actions = compute_diff_for_test(
        &[dir_entry("docs")],
        &[dir_entry("docs")],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert_eq!(
        actions,
        vec![SyncAction::Skip {
            rel_path: "docs".to_string()
        }]
    );
}

#[test]
fn test_compute_diff_creates_missing_directory_before_files() {
    let actions = compute_diff_for_test(
        &[dir_entry("empty"), entry("empty/file.txt", 4, 100)],
        &[],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert!(
        matches!(actions[0], SyncAction::CreateDir { ref rel_path, .. } if rel_path == "empty")
    );
    assert!(
        matches!(actions[1], SyncAction::Upload { ref rel_path, .. } if rel_path == "empty/file.txt")
    );
}

#[test]
fn test_compute_diff_deletes_empty_directory_after_children() {
    let actions = compute_diff_for_test(
        &[],
        &[dir_entry("old"), entry("old/file.txt", 4, 100)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::CloudToLocal,
            delete: true,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert!(
        matches!(actions[0], SyncAction::Delete { ref rel_path, .. } if rel_path == "old/file.txt")
    );
    assert!(matches!(actions[1], SyncAction::Delete { ref rel_path, .. } if rel_path == "old"));
}

#[test]
fn test_both_mtime_none_equal_size_is_skip() {
    let actions = compute_diff_for_test(
        &[entry_no_mtime("file.txt", 42)],
        &[entry_no_mtime("file.txt", 42)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert_eq!(
        actions,
        vec![SyncAction::Skip {
            rel_path: "file.txt".to_string()
        }]
    );
}

#[test]
fn test_one_mtime_none_still_detects_size_change() {
    let actions = compute_diff_for_test(
        &[entry_no_mtime("file.txt", 100)],
        &[entry("file.txt", 42, 101)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert_eq!(actions.len(), 1);
    assert!(matches!(
        &actions[0],
        SyncAction::Upload { rel_path, change: ChangeKind::SizeOrTime, .. }
        if rel_path == "file.txt"
    ));
}

#[test]
fn test_compute_diff_transfers_when_mtime_diff_is_larger_than_two_seconds() {
    let actions = compute_diff_for_test(
        &[entry("changed.txt", 42, 100)],
        &[entry("changed.txt", 42, 103)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::CloudToLocal,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert!(matches!(
        actions[0],
        SyncAction::Download {
            change: ChangeKind::SizeOrTime,
            ..
        }
    ));
    assert_eq!(actions[0].relative_path(), "changed.txt");
}

#[test]
fn test_compute_diff_adds_delete_actions_for_extra_target_files() {
    let actions = compute_diff_for_test(
        &[entry("keep.txt", 1, 1)],
        &[entry("keep.txt", 1, 1), entry("old.txt", 1, 1)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: true,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert!(actions.contains(&SyncAction::Delete {
        rel_path: "old.txt".to_string(),
        target: SyncTarget::Cloud,
        target_abs: "/remote/old.txt".to_string(),
    }));
}

#[test]
fn test_local_to_cloud_skips_on_equal_size_ignores_mtime() {
    let actions = compute_diff_for_test(
        &[entry("file.txt", 42, 100)],
        &[entry("file.txt", 42, 999)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert_eq!(
        actions,
        vec![SyncAction::Skip {
            rel_path: "file.txt".to_string()
        }]
    );
}

#[test]
fn test_local_to_cloud_detects_size_change() {
    let actions = compute_diff_for_test(
        &[entry("file.txt", 100, 100)],
        &[entry("file.txt", 42, 100)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::LocalToCloud,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert_eq!(actions.len(), 1);
    assert!(matches!(
        &actions[0],
        SyncAction::Upload { rel_path, change: ChangeKind::SizeOrTime, .. }
        if rel_path == "file.txt"
    ));
}

#[test]
fn test_cloud_to_local_detects_mtime_change() {
    let actions = compute_diff_for_test(
        &[entry("file.txt", 42, 100)],
        &[entry("file.txt", 42, 105)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::CloudToLocal,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert_eq!(actions.len(), 1);
    assert!(matches!(
        &actions[0],
        SyncAction::Download { rel_path, change: ChangeKind::SizeOrTime, .. }
        if rel_path == "file.txt"
    ));
}

#[test]
fn test_cloud_to_local_skips_on_equal_size_and_mtime() {
    let actions = compute_diff_for_test(
        &[entry("file.txt", 42, 100)],
        &[entry("file.txt", 42, 101)],
        SyncDiffOptions {
            replace_directories: false,
            direction: SyncDirection::CloudToLocal,
            delete: false,
            local_root: std::path::PathBuf::from("local"),
            cloud_root: "/remote".to_string(),
        },
    );

    assert_eq!(
        actions,
        vec![SyncAction::Skip {
            rel_path: "file.txt".to_string()
        }]
    );
}
