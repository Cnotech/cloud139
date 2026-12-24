//! 列表参数、签名地址及公开元数据。
use cloud139::{
    ClientError, Cloud139, Config, list::ListOptions, list::ListPagesOptions, list::ThumbnailMode,
};
use httpmock::prelude::*;
use serde_json::json;

fn client(server: &MockServer) -> Cloud139 {
    Cloud139::new({
        let mut cfg = Config::default();
        cfg.personal_cloud_host = Some(server.base_url());
        cfg
    })
    .unwrap()
}

#[tokio::test]
async fn modes_filter_signed_urls_and_preserve_metadata() {
    for mode in [
        ThumbnailMode::None,
        ThumbnailMode::Standard,
        ThumbnailMode::WithOriginal,
    ] {
        let server = MockServer::start();
        let mut request = json!({"parentFileId":"/", "orderBy":"updated_at","orderDirection":"DESC",
            "pageInfo":{"pageCursor":"","pageSize":100}});
        if mode == ThumbnailMode::Standard {
            request["imageThumbnailStyleList"] = json!(["Small", "Large"]);
        } else if mode == ThumbnailMode::WithOriginal {
            request["imageThumbnailStyleList"] = json!(["Small", "Large", "Original"]);
        }
        let urls = json!([
            {"style":"Original","url":"signed-original"},
            {"style":"Small","url":"signed-small"},
            {"style":"Large","url":" "},
            {"style":"large","url":"signed-large"}
        ]);
        server.mock(|when, then| {
            when.method(POST).path("/file/list").json_body(request);
            then.json_body(json!({"success":true, "data":{"items":[
                {"fileId":"id-a","name":"a","type":"file","size":0,"updatedAt":"2026-07-01T12:34:56.123+08:00","thumbnailUrls":urls},
                {"fileId":"id-b","name":"b","type":"folder","size":-1,"thumbnailUrls":urls},
                {"fileId":"id-c","name":"c","type":"file","thumbnailUrls":[{"style":"Small","url":"signed-c"}]},
                {"fileId":"id-d","name":"d","type":"file","thumbnailUrls":[{"style":"Original","url":"signed-d"}]}
            ]}}));
        });
        let mut options = ListOptions::default();
        options.thumbnails = mode;
        let result = client(&server)
            .personal()
            .list_with_options("/", options)
            .await
            .unwrap();
        assert!(!format!("{result:?}").contains("signed-"));
        let items = &result.items;
        assert_eq!(items[0].size, Some(0));
        assert_eq!(
            items[0].modified.unwrap().to_rfc3339(),
            "2026-07-01T04:34:56.123+00:00"
        );
        assert!(items[1].thumbnails.is_empty());
        assert_eq!(items[1].size, None);
        assert_eq!(items[2].size, None);
        assert_eq!(items[2].modified, None);
        assert_eq!(items[3].thumbnails.preferred(), None);
        let thumbs = &items[0].thumbnails;
        if mode == ThumbnailMode::None {
            assert!(items.iter().all(|i| i.thumbnails.is_empty()));
        } else {
            assert_eq!(thumbs.small(), Some("signed-small"));
            assert_eq!(thumbs.preferred(), Some("signed-large"));
            assert_eq!(items[2].thumbnails.preferred(), Some("signed-c"));
            assert_eq!(
                thumbs.original(),
                (mode == ThumbnailMode::WithOriginal).then_some("signed-original")
            );
        }
    }
}

#[tokio::test]
async fn recursive_and_default_lists_skip_thumbnails_including_lookup() {
    let server = MockServer::start();
    for (id, item) in [
        ("/", json!({"name":"docs","fileId":"dir","type":"folder"})),
        (
            "dir",
            json!({"name":"a","fileId":"a","type":"file","thumbnailUrls":[{"style":"Large","url":"signed"}]}),
        ),
    ] {
        server.mock(|when,then|{
            when.method(POST).path("/file/list").json_body(json!({"parentFileId":id,
                "orderBy":"updated_at","orderDirection":"DESC","pageInfo":{"pageCursor":"","pageSize":100}}));
            then.json_body(json!({"success":true,"data":{"items":[item]}}));
        });
    }
    let account = client(&server);
    let cloud = account.personal();
    assert!(
        cloud.list("/docs").await.unwrap().items[0]
            .thumbnails
            .is_empty()
    );
    assert!(
        cloud.list_recursive("/docs").await.unwrap()[0].items[0]
            .thumbnails
            .is_empty()
    );
}

#[tokio::test]
async fn pages_are_lazy_and_file_ids_avoid_a_second_lookup() {
    use futures_util::TryStreamExt;
    let server = MockServer::start();
    let first = server.mock(|when, then| {
        when.method(POST).path("/file/list").json_body(json!({
            "parentFileId": "/", "orderBy": "updated_at", "orderDirection": "DESC",
            "pageInfo": {"pageCursor": "", "pageSize": 100}
        }));
        then.json_body(json!({"success":true,"data":{
            "items":[{"name":"a","type":"file","fileId":"one"}],"nextPageCursor":"next"
        }}));
    });
    let next = server.mock(|when, then| {
        when.path("/file/list")
            .json_body_includes(r#"{"pageInfo":{"pageCursor":"next"}}"#);
        then.json_body(
            json!({"success":true,"data":{"items":[{"name":"b","type":"folder","fileId":"two"}]}}),
        );
    });
    server.mock(|when, then| {
        when.path("/file/getDownloadUrl")
            .json_body(json!({"fileId":"one"}));
        then.json_body(json!({"success":true,"data":{"url":server.url("/blob")}}));
    });
    server.mock(|when, then| {
        when.path("/blob");
        then.body("data");
    });
    let account = client(&server);
    let cloud = account.personal();
    let mut pages = cloud.list_pages("/").await.unwrap();
    first.assert_calls(0);
    let page = pages.next_page().await.unwrap().unwrap();
    first.assert_calls(1);
    next.assert_calls(0);
    let mut opened = cloud.open_file(&page[0]).await.unwrap();
    assert_eq!(opened.try_next().await.unwrap().unwrap(), "data");
    assert_eq!(pages.next_page().await.unwrap().unwrap()[0].id, "two");
    assert!(pages.next_page().await.unwrap().is_none());
    first.assert_calls(1);
    next.assert_calls(1);
}

#[tokio::test]
async fn list_pages_applies_size_and_thumbnails_to_every_page() {
    let server = MockServer::start();
    for (cursor, next, name) in [("", "next", "a"), ("next", "", "b")] {
        server.mock(|when, then| {
            when.method(POST).path("/file/list").json_body(json!({
                "parentFileId": "/", "orderBy": "updated_at", "orderDirection": "DESC",
                "pageInfo": {"pageCursor": cursor, "pageSize": 1},
                "imageThumbnailStyleList": ["Small", "Large"]
            }));
            then.json_body(json!({"success":true, "data":{
                "items":[{"fileId":name,"name":name, "type":"file",
                    "thumbnailUrls":[{"style":"Small", "url":"signed-small"}]}],
                "nextPageCursor":next
            }}));
        });
    }
    let account = client(&server);
    let options = ListPagesOptions::default()
        .with_page_size(1)
        .with_thumbnails(ThumbnailMode::Standard);
    let mut pages = account
        .personal()
        .list_pages_with_options("/", options)
        .await
        .unwrap();
    for name in ["a", "b"] {
        let items = pages.next_page().await.unwrap().unwrap();
        assert_eq!(items[0].name, name);
        assert_eq!(items[0].thumbnails.preferred(), Some("signed-small"));
    }
    assert!(pages.next_page().await.unwrap().is_none());
}

#[tokio::test]
async fn list_pages_rejects_invalid_size_before_directory_lookup() {
    let server = MockServer::start();
    let lookup = server.mock(|when, then| {
        when.path("/file/list");
        then.status(500);
    });
    let account = client(&server);
    for size in [0, -1] {
        let options = ListPagesOptions::default().with_page_size(size);
        assert!(matches!(
            account
                .personal()
                .list_pages_with_options("/docs", options)
                .await,
            Err(ClientError::InvalidPagination)
        ));
    }
    lookup.assert_calls(0);
}

#[tokio::test]
async fn metadata_and_business_errors_are_structured() {
    let server = MockServer::start();
    server.mock(|when,then|{
        when.path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[{"name":"a","type":"file","fileId":"one","size":2}]}}));
    });
    let account = client(&server);
    let cloud = account.personal();
    assert!(cloud.metadata("/").await.unwrap().is_root());
    let item = cloud.metadata("/a").await.unwrap();
    assert_eq!(item.id, "one");
    assert_eq!(item.size, Some(2));
    assert!(cloud.metadata("/absent").await.unwrap_err().is_not_found());
    let server = MockServer::start();
    server.mock(|when, then| {
        when.path("/file/list");
        then.json_body(json!({"success":false,"code":"04000015","message":"临时故障"}));
    });
    let err = client(&server).personal().list("/").await.unwrap_err();
    assert!(err.is_transient());
    assert_eq!(err.api_code(), Some("04000015"));
}
