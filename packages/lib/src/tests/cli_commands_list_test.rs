use crate::models::list::parse_personal_time;

#[test]
fn test_parse_personal_time_empty() {
    assert_eq!(parse_personal_time(""), "");
}

#[test]
fn test_parse_personal_time_rfc3339() {
    let result = parse_personal_time("2024-01-01T00:00:00Z");
    assert!(result.contains("2024-01-01"));
}

#[test]
fn test_parse_personal_time_with_millis() {
    let result = parse_personal_time("2024-01-01T12:30:45.123456Z");
    assert!(result.contains("2024-01-01"));
    assert!(result.contains("12:30:45"));
}

#[test]
fn test_parse_personal_time_other_format() {
    let result = parse_personal_time("2024-01-01 12:30:45");
    assert!(result.contains("2024-01-01"));
}

#[test]
fn test_parse_personal_time_unknown_format() {
    let result = parse_personal_time("unknown");
    assert_eq!(result, "unknown");
}
