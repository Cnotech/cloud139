//! 下载前的「目标是不是目录」检查：按页找、命中即停。

use crate::error::ClientError;
use crate::{Cloud139, Config, EntryRef, services::download::DownloadOptions};
use httpmock::Method::POST;
use httpmock::prelude::*;
use serde_json::json;

fn config_for(server: &MockServer) -> Config {
    Config {
        account: "13800138000".to_string(),
        authorization: "test-authorization".to_string(),
        storage_type: "personal_new".to_string(),
        personal_cloud_host: Some(server.base_url()),
        ..Default::default()
    }
}

fn page(items: Vec<serde_json::Value>, cursor: &str) -> String {
    json!({
        "success": true,
        "code": "0000",
        "data": { "items": items, "nextPageCursor": cursor }
    })
    .to_string()
}

fn folder(id: &str, name: &str) -> serde_json::Value {
    json!({ "fileId": id, "name": name, "type": "folder" })
}

/// 目标在第一页：解析路径时同一次列表请求就能判断类型；第二页即使返回无效 JSON 也不应被请求。
#[tokio::test]
async fn download_dir_check_stops_at_first_page() {
    let server = MockServer::start();

    let first = server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .body_includes("\"pageCursor\":\"\"");
        then.status(200)
            .body(page(vec![folder("id-hit", "hit")], "cursor-2"));
    });
    let second = server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .body_includes("cursor-2");
        then.status(200).body("not-json");
    });

    let tmp = tempfile::tempdir().expect("tmp");
    let local = tmp.path().join("out.bin");
    let result = Cloud139::new(config_for(&server))
        .unwrap()
        .personal()
        .download_with_options("/hit", DownloadOptions::default().with_exact_path(&local))
        .await;

    let err = result.expect_err("目录不应被下载");
    assert!(matches!(
        err,
        ClientError {
            detail: crate::ClientErrorDetail::UnsupportedDownloadDirectory,
            ..
        }
    ));
    first.assert_calls(1);
    second.assert_calls(0);
}

#[tokio::test]
async fn public_link_and_download_fall_back_when_cdn_link_is_empty() {
    use httpmock::Method::GET;

    let server = MockServer::start();
    let config = config_for(&server);
    let blob = server.url("/blob");
    let listing = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"file","name":"file.txt","type":"file","size":4}
        ]}}));
    });
    let link = server.mock(|when, then| {
        when.method(POST)
            .path("/file/getDownloadUrl")
            .json_body(json!({"fileId":"file"}));
        then.json_body(json!({"success":true,"data":{"cdnUrl":"","url":blob}}));
    });
    let content = server.mock(|when, then| {
        when.method(GET).path("/blob");
        then.body("data");
    });
    assert_eq!(
        Cloud139::new(config.clone())
            .unwrap()
            .personal()
            .download_url(EntryRef::Id("file"))
            .await
            .unwrap(),
        blob
    );
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("file.txt");
    Cloud139::new(config.clone())
        .unwrap()
        .personal()
        .download_with_options(
            "/file.txt",
            DownloadOptions::default().with_exact_path(&target),
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(target).unwrap(), b"data");
    listing.assert_calls(1);
    link.assert_calls(2);
    content.assert_calls(1);
}

#[tokio::test]
async fn public_download_link_rejects_missing_url_and_missing_data() {
    let server = MockServer::start();
    let config = config_for(&server);
    for (id, response, expected) in [
        (
            "empty-url",
            json!({"success": true, "data": {"cdnUrl": "", "url": ""}}),
            "URL为空",
        ),
        ("missing-data", json!({"success": true}), "无数据"),
    ] {
        let request = server.mock(|when, then| {
            when.method(POST)
                .path("/file/getDownloadUrl")
                .json_body(json!({"fileId": id}));
            then.json_body(response);
        });
        let error = Cloud139::new(config.clone())
            .unwrap()
            .personal()
            .download_url(EntryRef::Id(id))
            .await
            .unwrap_err();
        assert!(
            matches!(error, ClientError {detail:crate::ClientErrorDetail::Api(message), ..} if message.message.contains(expected))
        );
        request.assert_calls(1);
    }
}

#[tokio::test]
async fn public_download_link_preserves_business_error_without_data() {
    let server = MockServer::start();
    let request = server.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.json_body(json!({"success":false,"message":"link denied"}));
    });
    let error = Cloud139::new(config_for(&server))
        .unwrap()
        .personal()
        .download_url(EntryRef::Id("file"))
        .await
        .unwrap_err();
    assert!(
        matches!(error, ClientError {detail:crate::ClientErrorDetail::Api(message), ..} if message.message.contains("link denied"))
    );
    request.assert_calls(1);
}
