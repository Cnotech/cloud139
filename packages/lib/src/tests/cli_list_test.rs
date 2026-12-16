use crate::models::list::parse_personal_time;

#[test]
fn test_parse_personal_time_edge_cases() {
    assert_eq!(parse_personal_time(""), None);
    assert!(
        parse_personal_time("2024-01-01T10:00:00Z")
            .unwrap()
            .to_rfc3339()
            .contains("2024")
    );
    assert!(
        parse_personal_time("2024-01-01T10:00:00.000")
            .unwrap()
            .to_rfc3339()
            .contains("2024")
    );
    assert!(
        parse_personal_time("2024-01-01 10:00:00")
            .unwrap()
            .to_rfc3339()
            .contains("2024")
    );
}
