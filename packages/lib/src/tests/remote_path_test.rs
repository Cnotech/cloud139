use crate::ClientError;
use crate::utils::remote_path;

#[test]
fn absolute_and_relative_paths_keep_distinct_roots() {
    assert_eq!(remote_path::parent("/"), "/");
    assert_eq!(remote_path::parent("/文件"), "/");
    assert_eq!(remote_path::parent("/目录/文件/"), "/目录");
    assert_eq!(remote_path::split_relative("文件"), ("", "文件"));
    assert_eq!(remote_path::split_relative("a/b/文件"), ("a/b", "文件"));
}

#[test]
fn relative_path_validation_checks_every_component_without_normalizing() {
    remote_path::validate_relative_path("目录/子目录/文件.txt").unwrap();
    for path in ["", "/a", "a/", "a//b", "a/./b", "a/../b", "NUL/b", "a/b."] {
        assert!(
            remote_path::validate_relative_path(path).is_err(),
            "{path:?}"
        );
    }
}

#[test]
fn normalizes_root_aliases_and_checks_names() {
    for path in ["", "/", "//", "/./", "/a/..", "a/../.", "/../../"] {
        assert_eq!(remote_path::normalize(path).unwrap(), "/");
        assert!(matches!(
            remote_path::non_root(path),
            Err(ClientError {
                detail: crate::ClientErrorDetail::CannotOperateOnRoot,
                ..
            })
        ));
    }
    assert_eq!(remote_path::normalize("//a/./b/../c/").unwrap(), "/a/c");
    for name in [
        "",
        ".",
        "..",
        "../escape",
        "/absolute",
        "a\\b",
        "C:escape",
        "x\n",
        "NUL",
        "COM1.txt",
        "x.",
        "x ",
    ] {
        assert!(remote_path::validate_name(name).is_err(), "{name:?}");
    }
}
