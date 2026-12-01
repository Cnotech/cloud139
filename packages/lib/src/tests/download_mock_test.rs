#![allow(dead_code)]

mod protocol {
    use httpmock::prelude::*;
    use serde_json::json;

    #[test]
    fn test_mock_download_personal_url() {
        let server = MockServer::start();

        let _m = server.mock(|when, then| {
            when.method(POST)
                .path("/file/getDownloadUrl")
                .json_body(json!({"fileId": "123"}));
            then.status(200).json_body(json!({
                "success": true,
                "data": {
                    "url": "http://example.com/file",
                    "cdnUrl": "http://cdn.example.com/file"
                }
            }));
        });
    }

    #[test]
    fn test_mock_download_family_url() {
        let server = MockServer::start();

        let _m = server.mock(|when, then| {
            when.method(POST)
                .path("/orchestration/familyCloud-rebuild/content/v1.0/getFileDownLoadURL");
            then.status(200).json_body(json!({
                "success": true,
                "data": {
                    "downloadURL": "http://family.example.com/download"
                }
            }));
        });
    }

    #[test]
    fn test_mock_download_group_url() {
        let server = MockServer::start();

        let _m = server.mock(|when, then| {
            when.method(POST)
                .path("/orchestration/group-rebuild/groupManage/v1.0/getGroupFileDownLoadURL");
            then.status(200).json_body(json!({
                "success": true,
                "data": {
                    "downloadURL": "http://group.example.com/download"
                }
            }));
        });
    }

    #[test]
    fn test_mock_download_route_policy() {
        let server = MockServer::start();

        let _m = server.mock(|when, then| {
            when.method(POST).path("/user/route/qryRoutePolicy");
            then.status(200).json_body(json!({
                "success": true,
                "data": {
                    "routePolicyList": [
                        {"modName": "personal", "httpsUrl": server.url("/")}
                    ]
                }
            }));
        });
    }
}

mod download_path_tests {
    use crate::DownloadOptions;
    use std::path::Path;

    #[test]
    fn test_resolve_local_path_with_directory() {
        let result = DownloadOptions {
            local_path: Some(Path::new("/local/dir/")),
            ..DownloadOptions::default()
        }
        .destination("/remote/path/file.txt")
        .unwrap();
        assert!(result.ends_with("file.txt"));
        assert!(result.starts_with("/local/dir/"));
    }

    #[test]
    fn test_resolve_local_path_no_local_path() {
        let result = DownloadOptions::default()
            .destination("/remote/path/myfile.zip")
            .unwrap();
        assert_eq!(result, Path::new("myfile.zip"));
    }

    #[test]
    fn test_resolve_local_path_explicit_file() {
        let result = DownloadOptions {
            local_path: Some(Path::new("/local/renamed.txt")),
            ..DownloadOptions::default()
        }
        .destination("/remote/path/original.txt")
        .unwrap();
        assert_eq!(result, Path::new("/local/renamed.txt"));
    }

    #[test]
    fn test_resolve_local_path_empty_remote() {
        let result = DownloadOptions::default().destination("").unwrap();
        assert_eq!(result, Path::new("download"));
    }

    #[test]
    fn test_resolve_local_path_basic() {
        let _result = DownloadOptions::default().destination("test.txt").unwrap();
        let _result2 = DownloadOptions::default()
            .destination("folder/test.txt")
            .unwrap();
        let _result3 = DownloadOptions {
            local_path: Some(Path::new("output.txt")),
            ..DownloadOptions::default()
        }
        .destination("test.txt")
        .unwrap();
        let _result4 = DownloadOptions {
            local_path: Some(Path::new("downloads")),
            ..DownloadOptions::default()
        }
        .destination("test.txt")
        .unwrap();
    }
}
