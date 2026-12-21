use crate::client::api::upload::get_part_size;

#[test]
fn test_get_part_size_large_file() {
    let size_31gb: i64 = 31 * 1024 * 1024 * 1024;
    assert_eq!(get_part_size(size_31gb, 0), 512 * 1024 * 1024);
    let size_100gb: i64 = 100 * 1024 * 1024 * 1024;
    assert_eq!(get_part_size(size_100gb, 0), 512 * 1024 * 1024);
}

#[test]
fn test_get_part_size_small_file() {
    assert_eq!(get_part_size(1024 * 1024 * 10, 0), 100 * 1024 * 1024);
    assert_eq!(get_part_size(1024 * 1024 * 30, 0), 100 * 1024 * 1024);
}
