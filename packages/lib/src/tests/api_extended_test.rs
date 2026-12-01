#![allow(dead_code)]

mod protocol {
    use crate::client::http::HttpClientWrapper;
    use crate::config::Config;

    use crate::models::batch_ops::ApiResult;
    use crate::models::common::BaseResp;
    use crate::models::download::DownloadUrlResp;
    use crate::models::list::{PersonalFileItem, PersonalListResp};
    use crate::models::route::{QueryRoutePolicyResp, RoutePolicy};
    use crate::models::upload::PersonalUploadResp;

    #[test]
    fn test_http_client_wrapper_default() {
        let wrapper = HttpClientWrapper::new().unwrap();
        assert!(std::mem::size_of_val(&wrapper.client) > 0);
    }

    #[test]
    fn test_http_client_wrapper_new() {
        let wrapper = HttpClientWrapper::new().unwrap();
        assert!(std::mem::size_of_val(&wrapper.client) > 0);
    }

    #[tokio::test]
    async fn test_get_personal_cloud_host_with_cached_host() {
        let mut config = Config {
            personal_cloud_host: Some("https://cached.example.com".to_string()),
            ..Default::default()
        };

        let wrapper = HttpClientWrapper::new().unwrap();
        let result = wrapper.get_personal_cloud_host_for_test(&mut config).await;

        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "https://cached.example.com".to_string());
    }

    #[tokio::test]
    async fn test_get_personal_cloud_host_empty_account() {
        let mut config = Config {
            account: String::new(),
            authorization: "test".to_string(),
            ..Default::default()
        };

        let wrapper = HttpClientWrapper::new().unwrap();
        let result = wrapper.get_personal_cloud_host_for_test(&mut config).await;

        assert!(result.is_err());
    }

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
    async fn test_list_personal_files_empty_parent() {
        let config = Config {
            personal_cloud_host: Some("https://test.example.com".to_string()),
            account: "test@139.com".to_string(),
            authorization: "Basic dGVzdA==".to_string(),
            ..Default::default()
        };

        let wrapper = HttpClientWrapper::new().unwrap();
        let result = wrapper.list_personal_files_for_test(&config, "/").await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_check_file_exists_empty_parent() {
        let config = Config {
            personal_cloud_host: Some("https://test.example.com".to_string()),
            account: "test@139.com".to_string(),
            authorization: "Basic dGVzdA==".to_string(),
            ..Default::default()
        };

        let wrapper = HttpClientWrapper::new().unwrap();
        let result = wrapper
            .check_file_exists_for_test(&config, "/", "test.txt")
            .await;
        assert!(result.is_err());
    }

    #[test]
    fn test_base_resp_with_success() {
        let json = r#"{"success": true}"#;
        let resp: BaseResp = serde_json::from_str(json).unwrap();
        assert!(resp.success);
    }

    #[test]
    fn test_api_result_deserialize() {
        let json = r#"{"resultCode": "0", "resultDesc": "success"}"#;
        let result: ApiResult = serde_json::from_str(json).unwrap();
        assert_eq!(result.result_code, "0");
        assert_eq!(result.result_desc, Some("success".to_string()));
    }

    #[test]
    fn test_personal_list_resp_full() {
        let json = r#"{
            "success": true,
            "data": {
                "items": [
                    {
                        "fileId": "123",
                        "name": "test.txt",
                        "size": 1024,
                        "type": "file"
                    }
                ],
                "nextPageCursor": "abc"
            }
        }"#;
        let resp: PersonalListResp = serde_json::from_str(json).unwrap();
        assert!(resp.base.success);
        let data = resp.data.unwrap();
        assert_eq!(data.items.len(), 1);
        assert_eq!(data.next_page_cursor, Some("abc".to_string()));
    }

    #[test]
    fn test_personal_list_resp_no_data() {
        let json = r#"{"success": true}"#;
        let resp: PersonalListResp = serde_json::from_str(json).unwrap();
        assert!(resp.base.success);
        assert!(resp.data.is_none());
    }

    #[test]
    fn test_download_url_resp_with_cdn() {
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
        assert_eq!(
            resp.data.cdn_url,
            Some("http://cdn.example.com/file".to_string())
        );
    }

    #[test]
    fn test_download_url_resp_without_cdn() {
        let json = r#"{
            "success": true,
            "data": {
                "url": "http://example.com/file"
            }
        }"#;
        let resp: DownloadUrlResp = serde_json::from_str(json).unwrap();
        assert!(resp.base.success);
        assert_eq!(resp.data.url, Some("http://example.com/file".to_string()));
    }

    #[test]
    fn test_query_route_policy_resp_parse() {
        let json = r#"{
            "success": true,
            "code": "0",
            "message": "",
            "data": {
                "routePolicyList": [
                    {
                        "modName": "personal",
                        "httpsUrl": "https://personal.cloud.139.com"
                    },
                    {
                        "modName": "family",
                        "httpsUrl": "https://family.cloud.139.com"
                    }
                ]
            }
        }"#;
        let resp: QueryRoutePolicyResp = serde_json::from_str(json).unwrap();
        assert!(resp.success);
        assert_eq!(resp.data.route_policy_list.len(), 2);
    }

    #[test]
    fn test_personal_file_item_all_fields() {
        let json = r#"{
            "fileId": "123",
            "name": "test.txt",
            "size": 1024,
            "type": "file",
            "createdAt": "2024-01-01T00:00:00Z",
            "updatedAt": "2024-01-02T00:00:00Z",
            "createDate": "2024-01-01",
            "updateDate": "2024-01-02",
            "lastModified": "2024-01-03"
        }"#;
        let item: PersonalFileItem = serde_json::from_str(json).unwrap();
        assert_eq!(item.file_id, Some("123".to_string()));
        assert_eq!(item.name, Some("test.txt".to_string()));
        assert_eq!(item.size, Some(1024));
        assert_eq!(item.file_type, Some("file".to_string()));
    }

    #[test]
    fn test_personal_upload_resp_rapid_upload() {
        let json = r#"{
            "success": true,
            "data": {
                "fileId": "123",
                "fileName": "test.txt",
                "rapidUpload": true
            }
        }"#;
        let resp: PersonalUploadResp = serde_json::from_str(json).unwrap();
        assert!(resp.base.success);
        assert_eq!(resp.data.unwrap().rapid_upload, Some(true));
    }

    #[test]
    fn test_personal_upload_resp_file_exists() {
        let json = r#"{
            "success": true,
            "data": {
                "fileId": "123",
                "fileName": "test.txt",
                "exist": true
            }
        }"#;
        let resp: PersonalUploadResp = serde_json::from_str(json).unwrap();
        assert!(resp.base.success);
        assert_eq!(resp.data.unwrap().exist, Some(true));
    }

    #[test]
    fn test_personal_upload_resp_with_parts() {
        let json = r#"{
            "success": true,
            "data": {
                "fileId": "123",
                "fileName": "test.txt",
                "uploadId": "upload_123",
                "partInfos": [
                    {"partNumber": 1, "uploadUrl": "http://upload1.example.com"},
                    {"partNumber": 2, "uploadUrl": "http://upload2.example.com"}
                ]
            }
        }"#;
        let resp: PersonalUploadResp = serde_json::from_str(json).unwrap();
        let data = resp.data.unwrap();
        assert_eq!(data.part_infos.unwrap().len(), 2);
    }

    #[test]
    fn test_route_policy_full() {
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
    fn test_route_policy_empty() {
        let json = r#"{}"#;
        let policy: RoutePolicy = serde_json::from_str(json).unwrap();
        assert_eq!(policy.site_id, None);
        assert_eq!(policy.mod_name, None);
    }
}
