#![allow(dead_code)]

use crate::cli::ListArgs;
use crate::presentation::list::format_size;

#[test]
fn test_list_args_defaults() {
    let args = ListArgs {
        recursive: false,
        path: "/".to_string(),
        page: 1,
        page_size: 100,
        output: None,
    };
    assert_eq!(args.path, "/");
    assert_eq!(args.page, 1);
    assert_eq!(args.page_size, 100);
    assert_eq!(args.output, None);
}

#[test]
fn test_list_args_with_output() {
    let args = ListArgs {
        recursive: false,
        path: "/test".to_string(),
        page: 2,
        page_size: 50,
        output: Some("/tmp/output.json".to_string()),
    };
    assert_eq!(args.output, Some("/tmp/output.json".to_string()));
}

#[test]
fn test_list_args_custom_page() {
    let args = ListArgs {
        recursive: false,
        path: "/".to_string(),
        page: 5,
        page_size: 20,
        output: None,
    };
    assert_eq!(args.page, 5);
    assert_eq!(args.page_size, 20);
}

#[test]
fn test_format_size_zero() {
    assert_eq!(format_size(0), "0 B");
}

#[test]
fn test_format_size_very_large() {
    assert_eq!(format_size(10737418240), "10.00 GB");
    assert_eq!(format_size(107374182400), "100.00 GB");
}

#[test]
fn test_format_size_large_values() {
    assert_eq!(format_size(1073741824 * 5), "5.00 GB");
    assert_eq!(format_size(1073741824 * 10), "10.00 GB");
    assert_eq!(format_size(1073741824 * 100), "100.00 GB");
}
