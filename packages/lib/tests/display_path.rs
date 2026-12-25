use cloud139::{display_native_path, display_path};
use std::path::Path;

#[test]
fn native_paths_follow_the_local_platform() {
    let raw = r"\\?\C:\资料\文件";
    let expected = if cfg!(windows) {
        r"C:\资料\文件"
    } else {
        raw
    };
    assert_eq!(display_native_path(Path::new(raw)).to_string(), expected);
}

#[test]
fn simplifies_only_ordinary_windows_drive_paths() {
    assert_eq!(display_path(r"\\?\C:\"), r"C:\");
    assert_eq!(
        display_path(r"\\?\d:\资料\我的 文件.txt"),
        r"d:\资料\我的 文件.txt"
    );
    for path in [
        r"C:\资料",
        r"\\server\share\资料",
        r"\\?\UNC\server\share\资料",
        r"\\?\Volume{abcd}\目录",
        r"\\.\PhysicalDrive0",
        r"\\?\GLOBALROOT\Device\HarddiskVolume1",
        r"\\?\C:relative",
        r"\\?\1:\目录",
        r"\\?\C:\目录.",
        r"\\?\C:\尾空格 \文件",
        r"\\?\C:\con.txt",
        r"\\?\C:\LPT1",
        r"\\?\C:\a\..\b",
        r"/资料/\\?\D:\文件",
        "/home/user",
        "",
    ] {
        assert_eq!(display_path(path), path);
    }
}
