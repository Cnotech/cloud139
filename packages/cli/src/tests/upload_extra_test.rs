#![allow(dead_code)]

use crate::cli::UploadArgs;

#[test]
fn test_upload_args_default() {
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
    assert_eq!(args.remote_path, "/remote/");
}
