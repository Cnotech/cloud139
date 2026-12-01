use crate::models::list::parse_personal_time;

#[test]
fn test_parse_personal_time_edge_cases() {
    assert_eq!(parse_personal_time(""), "");
    assert!(parse_personal_time("2024-01-01T10:00:00Z").contains("2024"));
    assert!(parse_personal_time("2024-01-01T10:00:00.000").contains("2024"));
    assert!(parse_personal_time("2024-01-01 10:00:00").contains("2024"));
}
