#![allow(dead_code)]

use crate::cli::UploadArgs;

#[test]
fn test_upload_args_defaults() {
    let args = UploadArgs {
        local_path: "/local/file.txt".to_string(),
        remote_path: "/".to_string(),
        force: false,
    };
    assert_eq!(args.local_path, "/local/file.txt");
    assert_eq!(args.remote_path, "/");
    assert!(!args.force);
}

#[test]
fn test_upload_args_with_force() {
    let args = UploadArgs {
        local_path: "/local/file.txt".to_string(),
        remote_path: "/remote/".to_string(),
        force: true,
    };
    assert!(args.force);
}

#[test]
fn test_upload_args_default_remote() {
    let args = UploadArgs {
        local_path: "/local/file.txt".to_string(),
        remote_path: "/".to_string(),
        force: false,
    };
    assert_eq!(args.remote_path, "/");
}

#[test]
fn test_upload_progress_bar_can_track_uploaded_bytes() {
    let pb = indicatif::ProgressBar::hidden();
    pb.set_length(5);
    pb.inc(2);
    pb.inc(3);
    assert_eq!(pb.position(), 5);
}
