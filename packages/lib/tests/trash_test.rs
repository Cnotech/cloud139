//! 回收站公开接口、游标与永久删除的边界。
use cloud139::{ClientError, Cloud139, Config, EntryKind, trash::TrashListOptions};
use httpmock::prelude::*;
use serde_json::{Value, json};

fn client(server: &MockServer) -> Cloud139 {
    let mut config = Config::default();
    config.personal_cloud_host = Some(server.base_url());
    Cloud139::new(config).unwrap()
}

fn page(server: &MockServer, cursor: Option<&str>, size: i32, items: Value, next: Option<&str>) {
    server.mock(|when, then| {
        when.method(POST)
            .path("/recyclebin/list")
            .json_body(json!({"pageInfo":{"pageSize":size,"pageCursor":cursor}}));
        then.json_body(json!({"success":true,"data":{"items":items,"nextPageCursor":next}}));
    });
}

#[tokio::test]
async fn lists_one_page_at_a_time_and_preserves_opaque_cursor() {
    let server = MockServer::start();
    let cursor = "a+/b==";
    page(
        &server,
        None,
        100,
        json!([
            {"fileId":"f","type":"file","name":"同名","size":0,"trashedAt":"2026-01-02T12:00:00+08:00","remainingTime":0},
            {"fileId":"d","type":"folder","name":"同名","size":-1,"trashedAt":"invalid"},
            {"fileId":"legacy","type":"file","name":"旧格式","trashedAt":"2026-01-02 12:00:00"}
        ]),
        Some(cursor),
    );
    let account = client(&server);
    let drive = account.personal();
    let first = drive.list_trash().await.unwrap();
    assert_eq!(first.next_cursor.as_deref(), Some(cursor));
    assert_eq!(first.items.len(), 3);
    let file = &first.items[0];
    assert_eq!(file.id, "f");
    assert_eq!(file.name, "同名");
    assert_eq!(file.kind, EntryKind::File);
    assert_eq!(file.size, Some(0));
    assert_eq!(file.remaining_days, Some(0));
    assert_eq!(
        file.trashed_at.unwrap().to_rfc3339(),
        "2026-01-02T04:00:00+00:00"
    );
    let folder = &first.items[1];
    assert_eq!(folder.kind, EntryKind::Folder);
    assert_eq!(folder.id, "d");
    assert_eq!(folder.size, None);
    assert_eq!(folder.trashed_at, None);
    assert_eq!(folder.remaining_days, None);
    assert_eq!(first.items[2].trashed_at, file.trashed_at);

    page(&server, Some(cursor), 7, json!([]), Some(""));
    let options = TrashListOptions::default()
        .with_page_size(7)
        .with_cursor(first.next_cursor.unwrap());
    let last = drive.list_trash_with_options(options).await.unwrap();
    assert!(last.items.is_empty());
    assert_eq!(last.next_cursor, None);
}

#[tokio::test]
async fn invalid_arguments_never_send_a_request() {
    let server = MockServer::start();
    let requests = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let account = client(&server);
    let drive = account.personal();
    for size in [0, -1] {
        assert!(matches!(
            drive
                .list_trash_with_options(TrashListOptions::default().with_page_size(size))
                .await,
            Err(ClientError {
                detail: cloud139::ClientErrorDetail::InvalidPagination,
                ..
            })
        ));
    }
    assert!(
        drive
            .list_trash_with_options(TrashListOptions::default().with_cursor(""))
            .await
            .is_err()
    );
    for ids in [
        vec![],
        vec!["".into()],
        vec![" ".into()],
        vec!["/".into()],
        vec!["a".into(), "*".into()],
        vec!["a".into(), "a".into()],
        (0..101).map(|id| id.to_string()).collect(),
    ] {
        assert!(drive.restore_from_trash(&ids).await.is_err());
        assert!(drive.purge_from_trash(&ids).await.is_err());
    }
    requests.assert_calls(0);
}

fn completed_task<'a>(server: &'a MockServer, ids: &[String]) -> httpmock::Mock<'a> {
    let items: Vec<_> = ids
        .iter()
        .rev()
        .map(|id| json!({"fileId": id,"errCode":"0000"}))
        .collect();
    server.mock(|when, then| {
        when.method(POST)
            .path("/task/get")
            .json_body(json!({"taskId":"task"}));
        then.json_body(json!({"success":true,"data":{
            "taskInfo":{"taskId":"task","status":"Succeed"},
            "batchFileResults":items
        }}));
    })
}

#[tokio::test]
async fn restore_waits_for_the_whole_batch_in_any_result_order() {
    let server = MockServer::start();
    let ids: Vec<_> = (0..100).map(|id| id.to_string()).collect();
    let restore = server.mock(|when, then| {
        when.method(POST)
            .path("/recyclebin/batchRestore")
            .json_body(json!({"fileIds":ids}));
        then.json_body(json!({"success":true,"data":{"taskId":"task"}}));
    });
    let task = completed_task(&server, &ids);
    client(&server)
        .personal()
        .restore_from_trash(&ids)
        .await
        .unwrap();
    restore.assert_calls(1);
    task.assert_calls(1);
}

#[tokio::test]
async fn purge_checks_all_ids_across_pages_and_submits_only_selected_entries() {
    let server = MockServer::start();
    page(
        &server,
        None,
        100,
        json!([
            {"fileId":"a","type":"file","name":"a"},
            {"fileId":"other","type":"file","name":"a"}
        ]),
        Some("next"),
    );
    page(&server, Some("next"), 100, json!([]), Some("last"));
    page(
        &server,
        Some("last"),
        100,
        json!([{"fileId":"b","type":"folder","name":"b"}]),
        None,
    );
    let task = completed_task(&server, &["b".into(), "a".into()]);
    let purge = server.mock(|when, then| {
        when.method(POST)
            .path("/file/batchDelete")
            .json_body(json!({"fileIds":["b","a"]}));
        then.json_body(json!({"success":true,"data":{"taskId":"task"}}));
    });
    client(&server)
        .personal()
        .purge_from_trash(&["b".into(), "a".into()])
        .await
        .unwrap();
    purge.assert_calls(1);
    task.assert_calls(1);
}

#[tokio::test]
async fn purge_rejects_the_whole_batch_if_an_id_is_no_longer_in_trash() {
    let server = MockServer::start();
    page(
        &server,
        None,
        100,
        json!([{"fileId":"a","type":"file","name":"a"}]),
        None,
    );
    let delete = server.mock(|when, then| {
        when.path("/file/batchDelete");
        then.json_body(json!({"success":true}));
    });
    let err = client(&server)
        .personal()
        .purge_from_trash(&["a".into(), "restored".into()])
        .await
        .unwrap_err();
    assert!(err.is_not_found(), "{err:?}");
    delete.assert_calls(0);
}

#[tokio::test]
async fn purge_stops_on_cursor_cycles() {
    let server = MockServer::start();
    page(&server, None, 100, json!([]), Some("x"));
    page(&server, Some("x"), 100, json!([]), Some("y"));
    page(&server, Some("y"), 100, json!([]), Some("x"));
    let delete = server.mock(|when, then| {
        when.path("/file/batchDelete");
        then.json_body(json!({"success":true}));
    });
    let err = client(&server)
        .personal()
        .purge_from_trash(&["missing".into()])
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ClientError {
            detail: cloud139::ClientErrorDetail::Api(_),
            ..
        }
    ));
    delete.assert_calls(0);
}

#[tokio::test]
async fn partial_failure_and_business_errors_are_not_success() {
    let server = MockServer::start();
    page(
        &server,
        None,
        100,
        json!([{"fileId":"a","type":"file","name":"a"}]),
        None,
    );
    server.mock(|when, then| {
        when.path("/recyclebin/batchRestore");
        then.json_body(json!({"success":false,"code":"0401","message":"还原失败"}));
    });
    server.mock(|when, then| {
        when.path("/file/batchDelete");
        then.json_body(json!({"success":true,"data":{"items":[{"success":false}]}}));
    });
    let account = client(&server);
    let drive = account.personal();
    let ids = ["a".into()];
    assert_eq!(
        drive.restore_from_trash(&ids).await.unwrap_err().api_code(),
        Some("0401")
    );
    assert!(matches!(
        drive.purge_from_trash(&ids).await,
        Err(ClientError {
            detail: cloud139::ClientErrorDetail::Api(_),
            ..
        })
    ));
}

#[tokio::test]
async fn list_failures_do_not_look_like_empty_pages() {
    for response in [
        json!({"success":false,"message":"失败"}),
        json!({"success":true}),
        json!({"success":true,"data":{"items":[{"fileId":"/","type":"folder","name":"root"}]}}),
    ] {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.path("/recyclebin/list");
            then.json_body(response);
        });
        assert!(client(&server).personal().list_trash().await.is_err());
    }
}
