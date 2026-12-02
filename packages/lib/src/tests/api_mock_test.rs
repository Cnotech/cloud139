#![allow(dead_code)]

use crate::client::http::HttpClientWrapper;
use crate::config::Config;

#[tokio::test]
async fn test_get_personal_cloud_host_cached() {
    let mut config = Config {
        personal_cloud_host: Some("cached-host.example.com".to_string()),
        ..Default::default()
    };
    let http_client = HttpClientWrapper::new().unwrap();
    let host = http_client
        .get_personal_cloud_host_for_test(&mut config)
        .await;

    assert!(host.is_ok());
    assert_eq!(host.unwrap(), "cached-host.example.com");
}
