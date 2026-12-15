//! 列表条目的缩略图直链：按 `Large` → `Small` → 任意非空选取，缺失时为 `None`。

use cloud139::{Cloud139, Config};
use httpmock::{Mock, prelude::*};
use serde_json::{Value, json};

fn client(server: &MockServer) -> Cloud139 {
    Cloud139::new(Config {
        personal_cloud_host: Some(server.base_url()),
        ..Config::default()
    })
    .unwrap()
}

fn listing<'a>(server: &'a MockServer, parent: &str, items: Value) -> Mock<'a> {
    server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .json_body_includes(json!({"parentFileId": parent}).to_string());
        then.json_body(json!({"success": true, "data": {"items": items}}));
    })
}

fn file_item(id: &str, name: &str, thumbnails: Value) -> Value {
    json!({
        "fileId": id,
        "name": name,
        "type": "file",
        "size": 1,
        "thumbnailUrls": thumbnails,
    })
}

fn thumbnail(style: &str, url: &str) -> Value {
    json!({"style": style, "url": url})
}

async fn first_thumbnail_url(server: &MockServer, items: Value) -> Option<String> {
    listing(server, "/", items);
    client(server).list("/").await.unwrap().items[0]
        .thumbnail_url
        .clone()
}

/// 同一响应同时给出多种尺寸时，优先取 `Large`。
#[tokio::test]
async fn prefers_large_thumbnail_over_small_and_unstyled_urls() {
    let server = MockServer::start();
    let url = first_thumbnail_url(
        &server,
        json!([file_item(
            "note",
            "note.txt",
            json!([
                thumbnail("Small", "https://cdn/small.jpg"),
                thumbnail("Large", "https://cdn/large.jpg"),
                {"url": "https://cdn/raw.jpg"},
            ]),
        )]),
    )
    .await;
    assert_eq!(url.as_deref(), Some("https://cdn/large.jpg"));
}

/// 没有 `Large`（或其地址为空）时回退到 `Small`。
#[tokio::test]
async fn falls_back_to_small_when_large_is_missing_or_empty() {
    let server = MockServer::start();
    let url = first_thumbnail_url(
        &server,
        json!([file_item(
            "note",
            "note.txt",
            json!([
                thumbnail("Large", ""),
                {"style": "Original", "url": "https://cdn/original.jpg"},
                thumbnail("Small", "https://cdn/small.jpg"),
            ]),
        )]),
    )
    .await;
    assert_eq!(url.as_deref(), Some("https://cdn/small.jpg"));
}

/// 没有 `Large` 和 `Small` 时取任意非空地址。
#[tokio::test]
async fn falls_back_to_any_non_empty_url_without_matching_style() {
    let server = MockServer::start();
    let url = first_thumbnail_url(
        &server,
        json!([file_item(
            "note",
            "note.txt",
            json!([{"style": "Original", "url": "https://cdn/original.jpg"}]),
        )]),
    )
    .await;
    assert_eq!(url.as_deref(), Some("https://cdn/original.jpg"));
}

/// 地址为空的条目不算可用，跳过空地址继续找。
#[tokio::test]
async fn skips_empty_urls_instead_of_stopping_at_the_first_entry() {
    let server = MockServer::start();
    let url = first_thumbnail_url(
        &server,
        json!([file_item(
            "note",
            "note.txt",
            json!([{"url": ""}, {"style": "Original", "url": "https://cdn/original.jpg"}]),
        )]),
    )
    .await;
    assert_eq!(url.as_deref(), Some("https://cdn/original.jpg"));
}

/// 响应没有缩略图地址、地址全为空或目录条目时，字段为 `None`。
#[tokio::test]
async fn leaves_thumbnail_url_none_without_usable_urls() {
    let server = MockServer::start();
    let without_field = json!({"fileId": "a", "name": "a.txt", "type": "file", "size": 1});
    let empty_array = file_item("b", "b.txt", json!([]));
    let empty_urls = file_item("c", "c.txt", json!([thumbnail("Large", ""), {"url": null}]));
    let folder = json!({"fileId": "docs", "name": "docs", "type": "folder"});
    listing(
        &server,
        "/",
        json!([without_field, empty_array, empty_urls, folder]),
    );
    let items = client(&server).list("/").await.unwrap().items;
    assert_eq!(items.len(), 4);
    assert!(items.iter().all(|item| item.thumbnail_url.is_none()));
}

/// 递归列表（同步扫描路径）不请求缩略图，条目即使带地址也不填充。
#[tokio::test]
async fn recursive_listing_leaves_thumbnail_url_none() {
    let server = MockServer::start();
    listing(
        &server,
        "/",
        json!([
            file_item(
                "note",
                "note.txt",
                json!([thumbnail("Large", "https://cdn/large.jpg")]),
            ),
            json!({"fileId": "docs", "name": "docs", "type": "folder"}),
        ]),
    );
    listing(&server, "docs", json!([]));
    let groups = client(&server).list_recursive("/").await.unwrap();
    let items: Vec<_> = groups.into_iter().flat_map(|group| group.items).collect();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|item| item.thumbnail_url.is_none()));
}
