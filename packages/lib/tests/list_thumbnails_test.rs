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
async fn directory_order_is_sent_on_every_cursor_page() {
    use cloud139::list::ListOrder;
    for (order, field, direction) in [
        (ListOrder::NameAsc, "name", "ASC"),
        (ListOrder::NameDesc, "name", "DESC"),
        (ListOrder::ModifiedAsc, "updated_at", "ASC"),
        (ListOrder::default(), "updated_at", "DESC"),
    ] {
        let server = MockServer::start();
        let account = client(&server);
        let options = ListPagesOptions::default()
            .with_order(order)
            .with_page_size(1);
        let mut pages = account
            .personal()
            .list_pages_with_options("/", options)
            .await
            .unwrap();
        for (cursor, next, id) in [("", "second", "a"), ("second", "", "b")] {
            let request = server.mock(|when, then| {
                when.method(POST).path("/file/list").json_body(json!({
                    "parentFileId": "/", "orderBy": field, "orderDirection": direction,
                    "pageInfo": {"pageCursor": cursor, "pageSize": 1}
                }));
                then.json_body(json!({"success":true,"data":{
                    "items":[{"fileId":id,"name":id,"type":"file"}],"nextPageCursor":next
                }}));
            });
            assert_eq!(
                pages.next_page_with_info().await.unwrap().unwrap().items[0].id,
                id
            );
            request.assert_calls(1);
        }
        assert!(pages.next_page().await.unwrap().is_none());
        let first = server.mock(|when, then| {
            when.method(POST).path("/file/search").json_body(json!({
                "parentFileId": "/", "orderBy": field, "orderDirection": direction,
                "pageInfo": {"pageCursor": "", "pageSize": 1},
                "recursive":false,"returnTotalCount":true
            }));
            then.json_body(json!({"success":true,"data":{
                "totalCount":1000,"items":[{"name":"a","fileId":"a","type":"file"}],"nextPageCursor":"next"
            }}));
        });
        let counted = account
            .personal()
            .list_with_options(
                "/",
                ListOptions::default().with_order(order).with_page_size(1),
            )
            .await
            .unwrap();
        first.assert_calls(1);
        assert_eq!(counted.total, 1000);
        assert!(counted.has_more);
    }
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
            request["recursive"] = false.into();
            request["returnTotalCount"] = true.into();
            when.method(POST).path("/file/search").json_body(request);
            then.json_body(json!({"success":true, "data":{"totalCount":4,"items":[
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
        if id == "dir" {
            for recursive in [false, true] {
                let mut item = item.clone();
                item["parentFileId"] = json!(id);
                server.mock(|when,then|{
                    when.method(POST).path("/file/search").json_body(json!({"parentFileId":id,
                        "recursive":recursive,"returnTotalCount":true,
                        "orderBy":"updated_at","orderDirection":"DESC","pageInfo":{"pageCursor":"","pageSize":100}}));
                    then.json_body(json!({"success":true,"data":{"totalCount":1,"items":[item]}}));
                });
            }
        }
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
    let page = pages.next_page_with_info().await.unwrap().unwrap();
    first.assert_calls(1);
    next.assert_calls(0);
    let mut opened = cloud.open_file(&page.items[0]).await.unwrap();
    assert_eq!(opened.try_next().await.unwrap().unwrap(), "data");
    assert_eq!(
        pages.next_page_with_info().await.unwrap().unwrap().items[0].id,
        "two"
    );
    assert!(pages.next_page_with_info().await.unwrap().is_none());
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
        let page = pages.next_page_with_info().await.unwrap().unwrap();
        assert_eq!(page.has_more, name == "a");
        assert_eq!(page.path.as_deref(), Some("/"));
        let items = page.items;
        assert_eq!(items[0].name, name);
        assert_eq!(items[0].thumbnails.preferred(), Some("signed-small"));
    }
    assert!(pages.next_page_with_info().await.unwrap().is_none());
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
            Err(ClientError {
                detail: cloud139::ClientErrorDetail::InvalidPagination,
                ..
            })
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
        when.path("/file/search");
        then.json_body(json!({"success":false,"code":"04000015","message":"临时故障"}));
    });
    let err = client(&server).personal().list("/").await.unwrap_err();
    assert!(err.is_transient());
    assert_eq!(err.api_code(), Some("04000015"));
}

#[tokio::test]
async fn list_pages_retries_mapping_failure_and_reads_a_full_final_page() {
    let server = MockServer::start();
    let first = server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .body_includes(r#""pageCursor":"""#);
        then.json_body(json!({"success":true,"data":{"items":[],"nextPageCursor":"next"}}));
    });
    let mut invalid = server.mock(|when, then| {
        when.method(POST).path("/file/list").body_includes(r#""pageCursor":"next""#);
        then.json_body(json!({"success":true,"data":{"items":[{"name":"missing-id","type":"file"}],"nextPageCursor":"ignored"}}));
    });
    let account = client(&server);
    let mut pages = account.personal().list_pages("/").await.unwrap();
    let empty = pages.next_page_with_info().await.unwrap().unwrap();
    assert!(empty.items.is_empty());
    assert!(empty.has_more);
    assert!(pages.next_page_with_info().await.is_err());
    first.assert_calls(1);
    invalid.assert_calls(1);
    invalid.delete();

    let items: Vec<_> = (0..100)
        .map(|n| json!({"fileId":format!("item-{n}"),"name":format!("file-{n}"),"type":"file"}))
        .collect();
    let end = server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .body_includes(r#""pageCursor":"next""#);
        then.json_body(json!({"success":true,"data":{"items":items,"nextPageCursor":""}}));
    });
    let last = pages.next_page_with_info().await.unwrap().unwrap();
    assert_eq!(last.items.len(), 100);
    assert!(!last.has_more);
    assert!(pages.next_page_with_info().await.unwrap().is_none());
    end.assert_calls(1);
}

#[tokio::test]
async fn list_pages_dropped_request_keeps_original_cursor() {
    let server = MockServer::start();
    let mut delayed = server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .body_includes(r#""pageCursor":"""#);
        then.delay(std::time::Duration::from_secs(2)).status(503);
    });
    let account = client(&server);
    let mut pages = account.personal().list_pages("/").await.unwrap();
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_millis(200),
            pages.next_page_with_info()
        )
        .await
        .is_err()
    );
    delayed.delete();
    let retry = server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .body_includes(r#""pageCursor":"""#);
        then.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    assert!(!pages.next_page_with_info().await.unwrap().unwrap().has_more);
    retry.assert_calls(1);
}

#[tokio::test]
async fn counted_listing_rejects_missing_or_inconsistent_totals() {
    for total in [json!(null), json!(2)] {
        let server = MockServer::start();
        let first = server.mock(|when, then| {
            when.method(POST).path("/file/search");
            then.json_body(json!({"success":true,"data":{"items":[],"totalCount":total}}));
        });
        let err = client(&server).personal().list("/").await.unwrap_err();
        if total.is_null() {
            first.assert_calls(1);
            assert_eq!(err.retries(), 0);
        } else {
            first.assert_calls(4);
            assert_eq!(err.retries(), 3);
            assert_eq!(err.kind(), cloud139::ClientErrorKind::EntryChanged);
        }
    }
}

#[tokio::test]
async fn inconsistent_total_restarts_both_listings_without_mixing_pages() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    for recursive in [false, true] {
        let server = MockServer::start();
        let first = server.mock(|when, then| {
            when.method(POST).path("/file/search").json_body_includes(
                json!({"recursive":recursive,"pageInfo":{"pageCursor":""}}).to_string(),
            );
            let calls = AtomicUsize::new(0);
            then.respond_with(move |_| {
                let stale = calls.fetch_add(1, Ordering::Relaxed) == 0;
                let id = if stale { "old" } else { "new" };
                let body = json!({"success":true,"data":{
                    "items":[{"fileId":id,"name":id,"type":"file","parentFileId":"/"}],
                    "totalCount": if stale {2} else {1},
                    "nextPageCursor":if stale {"more"} else {""}
                }});
                httpmock::HttpMockResponse::builder()
                    .status(200)
                    .body(body.to_string())
                    .build()
            });
        });
        let second = server.mock(|when, then| {
            when.method(POST)
                .path("/file/search")
                .json_body_includes(json!({"pageInfo":{"pageCursor":"more"}}).to_string());
            then.json_body(json!({"success":true,"data":{"items":[],"totalCount":1}}));
        });
        let drive = client(&server);
        let result = if recursive {
            drive
                .personal()
                .list_recursive("/")
                .await
                .unwrap()
                .remove(0)
        } else {
            drive.personal().list("/").await.unwrap()
        };
        assert_eq!(result.total, 1);
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].id, "new");
        first.assert_calls(2);
        second.assert_calls(1);
    }
}

#[tokio::test]
async fn recursive_listing_links_out_of_order_pages_without_listing_each_folder() {
    let server = MockServer::start();
    for (cursor, next, items) in [
        (
            "",
            "more",
            json!([{"fileId":"f","name":"a","type":"file","parentFileId":"d"}]),
        ),
        (
            "more",
            "",
            json!([{"fileId":"d","name":"dir","type":"folder","parentFileId":"/"}]),
        ),
    ] {
        server.mock(|when, then| {
            when.method(POST).path("/file/search").json_body_includes(
                json!({
                    "recursive":true,"parentFileId":"/","pageInfo":{"pageCursor":cursor}
                })
                .to_string(),
            );
            then.json_body(
                json!({"success":true,"data":{"items":items,"totalCount":2,"nextPageCursor":next}}),
            );
        });
    }
    let tree = client(&server)
        .personal()
        .list_recursive("/")
        .await
        .unwrap();
    assert_eq!(tree[1].items[0].path.as_deref(), Some("/dir/a"));
}

#[tokio::test]
async fn recursive_listing_rejects_disconnected_or_ambiguous_entries() {
    for (parent, name) in [
        ("other", "b"),
        ("file", "b"),
        ("b", "b"),
        ("/", "a"),
        ("/", ".."),
    ] {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/file/search");
            then.json_body(json!({"success":true,"data":{"totalCount":2,"items":[
                {"fileId":"file","name":"a","parentFileId":"/","type":"file"},
                {"fileId":"b","name":name,"parentFileId":parent,"type":"folder"}
            ]}}));
        });
        assert!(
            client(&server)
                .personal()
                .list_recursive("/")
                .await
                .is_err()
        );
    }
}
