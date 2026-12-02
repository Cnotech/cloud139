use crate::models::download::DownloadUrlData;
use crate::models::list::{PersonalFileItem, PersonalFileType, PersonalListResp};
use crate::models::route::RoutePolicy;
use crate::models::upload::{PersonalPartInfo, PersonalUploadData};

#[test]
fn test_personal_file_item_with_all_fields() {
    let json = r#"{
        "fileId": "123",
        "name": "test.txt",
        "size": 1024,
        "type": "file",
        "createdAt": "2024-01-01T00:00:00Z",
        "updatedAt": "2024-01-02T00:00:00Z"
    }"#;
    let item: PersonalFileItem = serde_json::from_str(json).unwrap();
    assert_eq!(item.file_id, Some("123".to_string()));
    assert_eq!(item.name, Some("test.txt".to_string()));
    assert_eq!(item.size, Some(1024));
    assert_eq!(item.file_type, Some(PersonalFileType::File));
}

#[test]
fn personal_file_item_rejects_unknown_type() {
    let json = r#"{"fileId":"123","name":"test","type":"unknown"}"#;
    assert!(serde_json::from_str::<PersonalFileItem>(json).is_err());
}

#[test]
fn test_personal_upload_data_defaults() {
    let json = r#"{}"#;
    let data: PersonalUploadData = serde_json::from_str(json).unwrap();
    assert_eq!(data.file_id, None);
    assert_eq!(data.file_name, None);
    assert!(data.part_infos.is_none());
    assert_eq!(data.exist, None);
}

#[test]
fn test_personal_part_info_deserialize() {
    let json = r#"{
        "partNumber": 1,
        "uploadUrl": "http://example.com/upload"
    }"#;
    let part: PersonalPartInfo = serde_json::from_str(json).unwrap();
    assert_eq!(part.part_number, 1);
    assert_eq!(part.upload_url, "http://example.com/upload");
}

#[test]
fn test_download_url_data_defaults() {
    let json = r#"{}"#;
    let data: DownloadUrlData = serde_json::from_str(json).unwrap();
    assert_eq!(data.url, None);
    assert_eq!(data.cdn_url, None);
    assert_eq!(data.file_name, None);
}

#[test]
fn test_route_policy_full_deserialize() {
    let json = r#"{
        "siteID": "site1",
        "siteCode": "code1",
        "modName": "personal",
        "httpUrl": "http://example.com",
        "httpsUrl": "https://example.com"
    }"#;
    let policy: RoutePolicy = serde_json::from_str(json).unwrap();
    assert_eq!(policy.site_id, Some("site1".to_string()));
    assert_eq!(policy.mod_name, Some("personal".to_string()));
    assert_eq!(policy.https_url, Some("https://example.com".to_string()));
}

#[test]
fn test_personal_list_data_without_next_cursor() {
    let json = r#"{
        "success": true,
        "data": {
            "items": []
        }
    }"#;
    let resp: PersonalListResp = serde_json::from_str(json).unwrap();
    let data = resp.data.unwrap();
    assert_eq!(data.next_page_cursor, None);
}
