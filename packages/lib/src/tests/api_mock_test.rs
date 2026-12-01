#![allow(dead_code)]

use crate::client::http::HttpClientWrapper;
use crate::config::Config;

#[tokio::test]
async fn test_get_file_id_by_path_root() {
    let config = Config::default();

    let result = crate::client::api::files::get_file_id_by_path(&config, "/").await;
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), "");
}

#[tokio::test]
async fn test_get_file_id_by_path_empty() {
    let config = Config::default();

    let result = crate::client::api::files::get_file_id_by_path(&config, "").await;
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), "");
}

#[tokio::test]
async fn test_get_file_id_by_path_with_host_cached() {
    let config = Config {
        personal_cloud_host: Some("https://cached.example.com".to_string()),
        ..Default::default()
    };

    let result = crate::client::api::files::get_file_id_by_path(&config, "/").await;
    assert!(result.is_ok());
}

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
