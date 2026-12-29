#![cfg(feature = "test-support")]

use cloud139::TestEndpoint;

#[test]
fn mock_services_only_accept_explicit_loopback_ports() {
    assert!(TestEndpoint::loopback("http://127.0.0.1:8080").is_ok());
    for invalid in [
        "http://127.0.0.1:0",
        "http://example.com:80",
        "http://127.0.0.1:80/path",
        "http://127.0.0.1:123@other",
    ] {
        assert!(TestEndpoint::loopback(invalid).is_err());
    }
}
