#![allow(dead_code)]

use crate::cli::DownloadArgs;
use std::path::{Path, PathBuf};

fn download_destination(remote: &str, local_path: Option<String>) -> PathBuf {
    let args = DownloadArgs {
        remote_path: remote.into(),
        local_path,
        recursive: false,
        overwrite: false,
        get_url: false,
    };
    args.download_options().destination(remote).unwrap()
}

#[test]
fn test_resolve_local_path_none() {
    let remote_path = "/test/file.txt";
    let local_path = None;
    let result = download_destination(remote_path, local_path);
    assert_eq!(result, Path::new("file.txt"));
}

#[test]
fn test_resolve_local_path_some_with_file() {
    let remote_path = "/test/file.txt";
    let local_path = Some("/local/path.txt".to_string());
    let result = download_destination(remote_path, local_path);
    assert_eq!(result, Path::new("/local/path.txt"));
}

#[test]
fn test_resolve_local_path_with_directory() {
    let remote_path = "/test/file.txt";
    let local_path = Some("/local/dir/".to_string());
    let result = download_destination(remote_path, local_path);
    assert_eq!(result, Path::new("/local/dir/file.txt"));
}

#[test]
fn test_resolve_local_path_with_dir_no_slash() {
    let remote_path = "/test/file.txt";
    let local_path = Some("/local/dir".to_string());
    let result = download_destination(remote_path, local_path);
    assert_eq!(result, Path::new("/local/dir"));
}

#[test]
fn test_resolve_local_path_no_extension() {
    let remote_path = "/test/myfile";
    let local_path = Some("/local/dir".to_string());
    let result = download_destination(remote_path, local_path);
    assert_eq!(result, Path::new("/local/dir"));
}

#[test]
fn test_resolve_local_path_empty_remote() {
    let remote_path = "";
    let local_path = None;
    let result = download_destination(remote_path, local_path);
    assert_eq!(result, Path::new("download"));
}

#[test]
fn test_resolve_local_path_only_slash() {
    let remote_path = "/";
    let local_path = None;
    let result = download_destination(remote_path, local_path);
    assert_eq!(result, Path::new("download"));
}

#[test]
fn test_resolve_local_path_with_txt_extension() {
    let remote_path = "/test/file";
    let local_path = Some("/local/dir/file.txt".to_string());
    let result = download_destination(remote_path, local_path);
    assert_eq!(result, Path::new("/local/dir/file.txt"));
}

#[test]
fn test_resolve_local_path_nested() {
    let remote_path = "/a/b/c/d/file.txt";
    let local_path = None;
    let result = download_destination(remote_path, local_path);
    assert_eq!(result, Path::new("file.txt"));
}

#[test]
fn test_resolve_local_path_target_is_dir() {
    let remote_path = "/test/file.txt";
    let local_path = Some("/local/dir/".to_string());
    let result = download_destination(remote_path, local_path);
    assert_eq!(result, Path::new("/local/dir/file.txt"));
}

#[test]
fn test_download_args_default() {
    let args = DownloadArgs {
        recursive: false,
        overwrite: false,
        get_url: false,
        remote_path: "/test.txt".to_string(),
        local_path: None,
    };
    assert_eq!(args.remote_path, "/test.txt");
    assert_eq!(args.local_path, None);
}

#[test]
fn test_download_args_with_local_path() {
    let args = DownloadArgs {
        recursive: false,
        overwrite: false,
        get_url: false,
        remote_path: "/test.txt".to_string(),
        local_path: Some("/local/path.txt".to_string()),
    };
    assert_eq!(args.local_path, Some("/local/path.txt".to_string()));
}

#[test]
fn test_download_progress_style_can_be_constructed() {
    let pb = indicatif::ProgressBar::hidden();
    pb.set_length(10);
    pb.inc(4);
    assert_eq!(pb.position(), 4);
}
