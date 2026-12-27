use crate::models::common::BaseResp;
use crate::models::download::DownloadUrlResp;
use crate::models::list::{PersonalEntry, PersonalListResp, PersonalThumbnail};
use crate::models::route::{QueryRoutePolicyResp, RoutePolicy};
use crate::models::upload::PersonalUploadResp;

#[test]
fn test_base_resp_deserialize() {
    let json = r#"{"success": true, "code": "0", "message": "ok"}"#;
    let resp: BaseResp = serde_json::from_str(json).unwrap();
    assert!(resp.success);
    assert_eq!(resp.code, Some("0".to_string()));
    assert_eq!(resp.message, Some("ok".to_string()));
}

#[test]
fn test_base_resp_default() {
    let json = r#"{"success": false}"#;
    let resp: BaseResp = serde_json::from_str(json).unwrap();
    assert!(!resp.success);
    assert_eq!(resp.code, None);
    assert_eq!(resp.message, None);
}

#[test]
fn test_query_route_policy_resp_deserialize() {
    let json = r#"{
        "success": true,
        "code": "0",
        "message": "ok",
        "data": {
            "routePolicyList": [
                {"modName": "personal", "httpsUrl": "https://example.com"}
            ]
        }
    }"#;
    let resp: QueryRoutePolicyResp = serde_json::from_str(json).unwrap();
    assert!(resp.success);
    assert_eq!(resp.data.route_policy_list.len(), 1);
    assert_eq!(
        resp.data.route_policy_list[0].mod_name,
        Some("personal".to_string())
    );
}

#[test]
fn test_route_policy_defaults() {
    let json = r#"{}"#;
    let policy: RoutePolicy = serde_json::from_str(json).unwrap();
    assert_eq!(policy.site_id, None);
    assert_eq!(policy.mod_name, None);
    assert_eq!(policy.https_url, None);
}

#[test]
fn test_personal_list_resp_deserialize() {
    let json = r#"{
        "success": true,
        "data": {
            "items": [
                {"fileId": "123", "name": "test.txt", "size": 1024}
            ],
            "nextPageCursor": "abc"
        }
    }"#;
    let resp: PersonalListResp = serde_json::from_str(json).unwrap();
    assert!(resp.base.success);
    let data = resp.data.unwrap();
    assert_eq!(data.items.len(), 1);
    assert_eq!(data.items[0].name, Some("test.txt".to_string()));
    assert_eq!(data.next_page_cursor, Some("abc".to_string()));
}

#[test]
fn test_personal_entry_defaults() {
    let json = r#"{}"#;
    let item: PersonalEntry = serde_json::from_str(json).unwrap();
    assert_eq!(item.file_id, None);
    assert_eq!(item.name, None);
    assert_eq!(item.size, None);
}

#[test]
fn test_personal_thumbnail() {
    let json = r#"{"style": "small", "url": "http://example.com/img.jpg"}"#;
    let thumb: PersonalThumbnail = serde_json::from_str(json).unwrap();
    assert_eq!(thumb.style, Some("small".to_string()));
    assert_eq!(thumb.url, Some("http://example.com/img.jpg".to_string()));
}

#[test]
fn test_personal_upload_resp_deserialize() {
    let json = r#"{
        "success": true,
        "data": {
            "fileId": "123",
            "fileName": "test.txt",
            "exist": false,
            "rapidUpload": true
        }
    }"#;
    let resp: PersonalUploadResp = serde_json::from_str(json).unwrap();
    assert!(resp.base.success);
    let data = resp.data.unwrap();
    assert_eq!(data.file_id, Some("123".to_string()));
    assert_eq!(data.exist, Some(false));
    assert_eq!(data.rapid_upload, Some(true));
}

#[test]
fn test_download_url_resp_deserialize() {
    let json = r#"{
        "success": true,
        "data": {
            "url": "http://example.com/file",
            "cdnUrl": "http://cdn.example.com/file",
            "fileName": "test.txt"
        }
    }"#;
    let resp: DownloadUrlResp = serde_json::from_str(json).unwrap();
    assert!(resp.base.success);
    let data = resp.data.unwrap();
    assert_eq!(data.url, Some("http://example.com/file".to_string()));
    assert_eq!(
        data.cdn_url,
        Some("http://cdn.example.com/file".to_string())
    );
    assert_eq!(data.file_name.as_deref(), Some("test.txt"));
}

#[test]
fn download_failure_preserves_api_error_without_data() {
    let response: DownloadUrlResp =
        serde_json::from_str(r#"{"success":false,"code":"404","message":"文件不存在"}"#).unwrap();
    assert!(!response.base.success);
    assert_eq!(response.base.code.as_deref(), Some("404"));
    assert_eq!(response.base.message.as_deref(), Some("文件不存在"));
    assert!(response.data.is_none());
}
