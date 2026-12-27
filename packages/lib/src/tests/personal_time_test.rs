use crate::models::list::parse_personal_time;

#[test]
fn rfc3339_preserves_seconds_and_fractional_precision() {
    for (raw, expected) in [
        ("2024-01-01T00:00:00Z", "2024-01-01T00:00:00+00:00"),
        (
            "2024-01-01T12:30:45.123456Z",
            "2024-01-01T12:30:45.123456+00:00",
        ),
    ] {
        assert_eq!(parse_personal_time(raw).unwrap().to_rfc3339(), expected);
    }
}

#[test]
fn legacy_personal_times_are_beijing_wall_clock() {
    let expected = parse_personal_time("2026-12-17T14:45:09.125Z");
    assert!(expected.is_some());
    for raw in [
        "2026-12-17 22:45:09.125",
        "2026-12-17T22:45:09.125",
        "2026-12-17T22:45:09.125+08:00",
        "2026-12-17T09:45:09.125-05:00",
    ] {
        assert_eq!(parse_personal_time(raw), expected, "{raw}");
    }
    for raw in ["2026-12-18 00:00:01", "20261218000001"] {
        assert_eq!(
            parse_personal_time(raw).unwrap().to_rfc3339(),
            "2026-12-17T16:00:01+00:00"
        );
    }
}

#[test]
fn rejects_empty_invalid_or_incomplete_times() {
    for invalid in ["", "invalid", "2026-12-17", "2026-02-30 10:00:00"] {
        assert_eq!(parse_personal_time(invalid), None, "{invalid}");
    }
}
