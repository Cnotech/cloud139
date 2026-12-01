use crate::ClientError;
use crate::utils::remote_path;

#[test]
fn normalizes_root_aliases_and_checks_names() {
    for path in ["", "/", "//", "/./", "/a/..", "a/../.", "/../../"] {
        assert_eq!(remote_path::normalize(path).unwrap(), "/");
        assert!(matches!(
            remote_path::non_root(path),
            Err(ClientError::CannotOperateOnRoot)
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
