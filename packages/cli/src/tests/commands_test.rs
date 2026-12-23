use crate::presentation::console::format_size;

#[test]
fn test_format_size_bytes() {
    assert_eq!(format_size(0), "0 B");
    assert_eq!(format_size(1), "1 B");
    assert_eq!(format_size(512), "512 B");
    assert_eq!(format_size(1023), "1023 B");
}

#[test]
fn test_format_size_kilobytes() {
    assert_eq!(format_size(1024), "1 KB");
    assert_eq!(format_size(1536), "1.5 KB");
    assert_eq!(format_size(10240), "10 KB");
    assert_eq!(format_size(1048575), "1024 KB");
}

#[test]
fn test_format_size_megabytes() {
    assert_eq!(format_size(1048576), "1 MB");
    assert_eq!(format_size(1572864), "1.5 MB");
    assert_eq!(format_size(10485760), "10 MB");
}

#[test]
fn test_format_size_gigabytes() {
    assert_eq!(format_size(1073741824), "1 GB");
    assert_eq!(format_size(1610612736), "1.5 GB");
    assert_eq!(format_size(10737418240), "10 GB");
}
