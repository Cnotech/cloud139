use crate::client::api::upload::get_part_size;
use crate::models::list::parse_personal_time;

#[test]
fn test_parse_personal_time_empty() {
    assert_eq!(parse_personal_time(""), None);
}

#[test]
fn test_parse_personal_time_rfc3339() {
    let result = parse_personal_time("2024-01-15T10:30:00+08:00");
    assert_eq!(result.unwrap().to_rfc3339(), "2024-01-15T02:30:00+00:00");
}

#[test]
fn test_parse_personal_time_iso() {
    let result = parse_personal_time("2024-01-15T10:30:00.123");
    assert!(result.unwrap().to_rfc3339().contains("2024-01-15"));
}

#[test]
fn test_parse_personal_time_plain() {
    let result = parse_personal_time("2024-01-15 10:30:00");
    assert!(result.unwrap().to_rfc3339().contains("2024-01-15"));
}

#[test]
fn test_parse_personal_time_already_formatted() {
    let result = parse_personal_time("2024-01-15 10:30:00");
    assert_eq!(result.unwrap().to_rfc3339(), "2024-01-15T10:30:00+00:00");
}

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
