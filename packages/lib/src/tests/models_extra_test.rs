#![allow(dead_code)]

use crate::models::common::BaseResp;
use crate::models::list::{PersonalFileItem, PersonalFileType, PersonalThumbnail};
use crate::models::route::RoutePolicy;
use crate::models::upload::PersonalUploadData;

#[test]
fn test_base_resp_deserialize_success() {
    let json = r#"{"success": true, "message": "ok"}"#;
    let resp: BaseResp = serde_json::from_str(json).unwrap();
    assert!(resp.success);
    assert_eq!(resp.message, Some("ok".to_string()));
}

#[test]
fn test_base_resp_deserialize_with_code() {
    let json = r#"{"success": false, "code": "500", "message": "error"}"#;
    let resp: BaseResp = serde_json::from_str(json).unwrap();
    assert!(!resp.success);
    assert_eq!(resp.code, Some("500".to_string()));
}

#[test]
fn test_route_policy_deserialize_full() {
    let json = r#"{
        "siteID": "123",
        "siteCode": "ABC",
        "modName": "personal",
        "httpUrl": "http://example.com",
        "httpsUrl": "https://example.com"
    }"#;
    let policy: RoutePolicy = serde_json::from_str(json).unwrap();
    assert_eq!(policy.mod_name, Some("personal".to_string()));
    assert_eq!(policy.https_url, Some("https://example.com".to_string()));
}

#[test]
fn test_route_policy_deserialize_partial() {
    let json = r#"{"modName": "personal"}"#;
    let policy: RoutePolicy = serde_json::from_str(json).unwrap();
    assert_eq!(policy.mod_name, Some("personal".to_string()));
    assert!(policy.site_id.is_none());
}

#[test]
fn test_personal_file_item_all_fields() {
    let json = r#"{
        "fileId": "12345",
        "name": "test.txt",
        "size": 1024,
        "type": "file",
        "createdAt": "2024-01-01T00:00:00Z",
        "updatedAt": "2024-01-02T00:00:00Z"
    }"#;
    let item: PersonalFileItem = serde_json::from_str(json).unwrap();
    assert_eq!(item.file_id, Some("12345".to_string()));
    assert_eq!(item.name, Some("test.txt".to_string()));
    assert_eq!(item.size, Some(1024));
    assert_eq!(item.file_type, Some(PersonalFileType::File));
}

#[test]
fn test_personal_thumbnail_deserialize() {
    let json = r#"{"style": "large", "url": "http://example.com/thumb.jpg"}"#;
    let thumb: PersonalThumbnail = serde_json::from_str(json).unwrap();
    assert_eq!(thumb.style, Some("large".to_string()));
    assert_eq!(thumb.url, Some("http://example.com/thumb.jpg".to_string()));
}

#[test]
fn test_personal_upload_data_with_exist() {
    let json = r#"{
        "fileId": "123",
        "fileName": "test.txt",
        "exist": true,
        "rapidUpload": true
    }"#;
    let data: PersonalUploadData = serde_json::from_str(json).unwrap();
    assert_eq!(data.file_id, Some("123".to_string()));
    assert_eq!(data.exist, Some(true));
    assert_eq!(data.rapid_upload, Some(true));
}
