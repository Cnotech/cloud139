//! 验证同一组公开接口的路径、条目和原始 ID 输入。
use cloud139::{
    ClientError, Cloud139, Config, Entry, EntryKind, EntryRef, download::OpenFileOptions,
    remove::RemoveOptions,
};
use httpmock::{Mock, prelude::*};
use serde_json::{Value, json};

fn client(server: &MockServer) -> Cloud139 {
    let mut config = Config::default();
    config.personal_cloud_host = Some(server.base_url());
    Cloud139::new(config).unwrap()
}

fn list<'a>(server: &'a MockServer, parent: &str, items: Value) -> Mock<'a> {
    server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .json_body_includes(json!({"parentFileId":parent}).to_string());
        then.json_body(json!({"success":true,"data":{"items":items}}));
    })
}

#[test]
fn entries_can_be_constructed_offline_with_optional_metadata() {
    let mut file = Entry::new("file-id", String::from("a.txt"), EntryKind::File);
    assert_eq!(EntryRef::from(&file), EntryRef::Id("file-id"));
    assert_eq!(file.name, "a.txt");
    assert!(file.is_file());
    assert_eq!(file.size, None);
    assert_eq!(file.modified, None);
    assert!(file.thumbnails.is_empty());
    assert_eq!(file.content_hash, None);
    assert_eq!(file.content_hash_algorithm, None);

    file.size = Some(1024);
    assert_eq!(file.size, Some(1024));

    let folder = Entry::new(String::from("dir-id"), "docs", EntryKind::Folder);
    assert!(folder.is_folder());
    assert_eq!(EntryRef::from(&folder), EntryRef::Id("dir-id"));
}

#[tokio::test]
async fn id_and_root_resolution_are_local_and_invalid_targets_never_send_requests() {
    let server = MockServer::start();
    let calls = server.mock(|when, then| {
        when.any_request();
        then.status(400);
    });
    let account = client(&server);
    let cloud = account.personal();
    let id = EntryRef::Id("private-id");
    id.validate_non_root().unwrap();
    assert_eq!(cloud.resolve_id(id).await.unwrap(), "private-id");
    assert!(!format!("{id:?}").contains("private-id"));
    for root in [EntryRef::Path("/abc/.."), EntryRef::Id("/")] {
        assert!(matches!(
            root.validate_non_root(),
            Err(ClientError::CannotOperateOnRoot)
        ));
        let entry = cloud.metadata(root).await.unwrap();
        assert!(entry.is_root() && entry.is_folder());
        assert_eq!(cloud.resolve_id(&entry).await.unwrap(), "/");
        assert!(matches!(
            cloud.open_file(root).await,
            Err(ClientError::CannotOperateOnRoot)
        ));
        assert!(matches!(
            cloud
                .remove_with_options(root, RemoveOptions::recursive())
                .await,
            Err(ClientError::CannotOperateOnRoot)
        ));
        assert!(cloud.rename(root, "new").await.is_err());
        assert!(cloud.mv(&[root], "/other").await.is_err());
    }
    for raw in ["", " ", "*", " id", "id\n", "a\0b"] {
        let bad = EntryRef::Id(raw);
        assert!(bad.validate_non_root().is_err());
        assert!(cloud.resolve_id(bad).await.is_err());
        assert!(cloud.download_url(bad).await.is_err());
        assert!(cloud.list_pages(bad).await.is_err());
        assert!(cloud.cp(&["/a".into(), bad], "/target").await.is_err());
    }
    calls.assert_calls(0);
}

#[tokio::test]
async fn entries_and_ids_skip_ancestors_and_urls_do_not_open_the_blob() {
    use futures_util::TryStreamExt;
    let server = MockServer::start();
    let root = list(
        &server,
        "/",
        json!([{"fileId":"dir-id","name":"dir","type":"folder"}]),
    );
    let children = list(
        &server,
        "dir-id",
        json!([{"fileId":"file-id","name":"a","type":"file","size":4}]),
    );
    let url = format!("{}?signature=private-test", server.url("/blob"));
    let link = server.mock(|when, then| {
        when.method(POST)
            .path("/file/getDownloadUrl")
            .json_body(json!({"fileId":"file-id"}));
        then.json_body(json!({"success":true,"data":{"url":url,"fileName":"a"}}));
    });
    let range = server.mock(|when, then| {
        when.method(GET).path("/blob").header("range", "bytes=1-2");
        then.status(206)
            .header("content-range", "bytes 1-2/4")
            .body("bc");
    });
    let blob = server.mock(|when, then| {
        when.method(GET).path("/blob");
        then.body("abcd");
    });
    let account = client(&server);
    let cloud = account.personal();
    let dir = cloud.list("/").await.unwrap().items.remove(0);
    assert!(dir.is_folder());
    assert_eq!(dir.id, "dir-id");
    let result = cloud.list(&dir).await.unwrap();
    assert!(result.path.is_none());
    let entry = &result.items[0];
    assert!(entry.is_file());
    assert!(!format!("{entry:?}").contains("file-id"));
    let id = cloud.resolve_id(entry).await.unwrap();
    assert_eq!(id, "file-id");
    assert_eq!(cloud.download_url(entry).await.unwrap(), url);
    assert_eq!(cloud.download_url(EntryRef::Id(&id)).await.unwrap(), url);
    link.assert_calls(2);
    blob.assert_calls(0);
    range.assert_calls(0);
    let mut file = cloud
        .open_file_with_options(EntryRef::Id(&id), OpenFileOptions::range(1..=2))
        .await
        .unwrap();
    assert_eq!(file.try_next().await.unwrap().unwrap(), "bc");
    let temp = tempfile::tempdir().unwrap();
    assert_eq!(
        cloud.download(entry, temp.path()).await.unwrap(),
        temp.path().join("a")
    );
    assert_eq!(std::fs::read(temp.path().join("a")).unwrap(), b"abcd");
    root.assert_calls(1);
    children.assert_calls(1);
    link.assert_calls(4);
    blob.assert_calls(1);
    range.assert_calls(1);
    let path = String::from("/dir/./a");
    assert_eq!(cloud.resolve_id(&path).await.unwrap(), id);
    root.assert_calls(2);
    children.assert_calls(2);
}

#[tokio::test]
async fn malformed_listing_ids_are_not_reusable() {
    for id in [
        Value::Null,
        json!(""),
        json!("/"),
        json!("*"),
        json!(" invalid"),
    ] {
        let server = MockServer::start();
        list(
            &server,
            "/",
            json!([{"fileId":id,"name":"a","type":"file"}]),
        );
        assert!(client(&server).personal().list("/").await.is_err());
    }
}

#[tokio::test]
async fn lookup_stops_on_the_matching_page_and_preserves_removal_guards() {
    let server = MockServer::start();
    let root = list(
        &server,
        "/",
        json!([{"fileId":"dir","name":"docs","type":"folder"}]),
    );
    for (cursor, next, items) in [
        ("", "two", json!([])),
        (
            "two",
            "three",
            json!([{"fileId":"f","name":"note","type":"file","size":12}]),
        ),
    ] {
        server.mock(|when, then| {
            when.method(POST).path("/file/list").json_body_includes(
                json!({"parentFileId":"dir","pageInfo":{"pageCursor":cursor}}).to_string(),
            );
            then.json_body(json!({"success":true,"data":{"items":items,"nextPageCursor":next}}));
        });
    }
    let extra = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let account = client(&server);
    let cloud = account.personal();
    let file = cloud.metadata(EntryRef::Id("f")).await.unwrap();
    assert_eq!(file.name, "note");
    assert_eq!(file.size, Some(12));
    let pending = cloud
        .prepare_remove(&file, Default::default())
        .await
        .unwrap();
    assert_eq!(pending.path(), "/docs/note");
    assert!(!pending.is_directory());
    assert!(matches!(
        cloud.remove(EntryRef::Id("dir")).await,
        Err(ClientError::RecursiveRemoveRequired)
    ));
    let dir = cloud
        .prepare_remove(EntryRef::Id("dir"), RemoveOptions::recursive())
        .await
        .unwrap();
    assert_eq!(dir.path(), "/docs");
    assert!(dir.is_directory());
    root.assert_calls(4);
    extra.assert_calls(0);
}

#[tokio::test]
async fn id_rename_and_mixed_batch_respect_conflicts_and_subtrees() {
    let server = MockServer::start();
    list(
        &server,
        "/",
        json!([
            {"fileId":"d","name":"docs","type":"folder"},
            {"fileId":"a","name":"a.txt","type":"file"},
            {"fileId":"b","name":"b.txt","type":"file"}
        ]),
    );
    list(
        &server,
        "d",
        json!([{"fileId":"child","name":"sub","type":"folder"}]),
    );
    let rename = server.mock(|when, then| {
        when.method(POST)
            .path("/file/update")
            .json_body_includes(json!({"fileId":"a","name":"new"}).to_string());
        then.json_body(json!({"success":true}));
    });
    let copy = server.mock(|when, then| {
        when.method(POST)
            .path("/file/batchCopy")
            .json_body(json!({"fileIds":["a","b"],"toParentFileId":"d"}));
        then.json_body(json!({"success":true,"data":{"taskId":"t"}}));
    });
    server.mock(|when, then| {
        when.method(POST).path("/task/get");
        then.json_body(json!({"success":true,"data":{
            "taskInfo":{"taskId":"t","status":"Succeed","progress":100},
            "batchFileResults":[{"fileId":"a","errCode":"0000"},{"fileId":"b","errCode":"0000"}]
        }}));
    });
    let extra = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let account = client(&server);
    let cloud = account.personal();
    let a = EntryRef::Id("a");
    let dir = EntryRef::Id("d");
    assert!(cloud.rename(a, "b.txt").await.is_err());
    assert!(
        !cloud
            .rename_with_options(a, "a.txt", Default::default())
            .await
            .unwrap()
    );
    assert!(cloud.rename(a, "new").await.unwrap());
    assert!(cloud.mv(&[dir], EntryRef::Id("child")).await.is_err());
    assert!(cloud.mv(&[a], EntryRef::Id("/")).await.is_err());
    cloud.cp(&[a, "/b.txt".into()], dir).await.unwrap();
    rename.assert_calls(1);
    copy.assert_calls(1);
    extra.assert_calls(0);
}

#[tokio::test]
async fn recursive_id_operations_keep_paths_and_empty_folders() {
    let server = MockServer::start();
    list(
        &server,
        "/",
        json!([{"fileId":"d","name":"docs","type":"folder"}]),
    );
    list(
        &server,
        "d",
        json!([{"fileId":"empty","name":"empty","type":"folder"}]),
    );
    list(&server, "empty", json!([]));
    let account = client(&server);
    let cloud = account.personal();
    let id = EntryRef::Id("d");
    let tree = cloud.list_recursive(id).await.unwrap();
    assert_eq!(tree[0].path.as_deref(), Some("/docs"));
    assert_eq!(tree[0].items[0].id, "empty");
    assert_eq!(tree[1].path.as_deref(), Some("/docs/empty"));
    let dir = tempfile::tempdir().unwrap();
    let options = cloud139::download::DownloadOptions::to_path(dir.path()).with_recursive();
    assert_eq!(
        cloud.download_with_options(id, options).await.unwrap(),
        dir.path()
    );
    assert!(dir.path().join("empty").is_dir());
}

#[tokio::test]
async fn unsafe_download_name_and_untyped_removal_are_rejected() {
    let server = MockServer::start();
    list(&server, "/", json!([{"fileId":"a","name":"a"}]));
    let link = server.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.json_body(
            json!({"success":true,"data":{"url":server.url("/blob"),"fileName":"../escape"}}),
        );
    });
    let extra = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let account = client(&server);
    let cloud = account.personal();
    let dir = tempfile::tempdir().unwrap();
    assert!(cloud.download(EntryRef::Id("a"), dir.path()).await.is_err());
    assert!(cloud.remove(EntryRef::Id("a")).await.is_err());
    assert!(cloud.remove("/a").await.is_err());
    link.assert_calls(1);
    extra.assert_calls(0);
}

#[tokio::test]
async fn id_copy_rejects_a_replacement_at_the_same_path() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let server = MockServer::start();
    let listing = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        let count = AtomicUsize::new(0);
        then.respond_with(move |_| {
            let id = if count.fetch_add(1, Ordering::Relaxed) == 0 {
                "old"
            } else {
                "new"
            };
            let body = json!({"success":true,"data":{"items":[
                {"fileId":id,"name":"a","type":"file"},
                {"fileId":"d","name":"docs","type":"folder"}
            ]}});
            httpmock::HttpMockResponse::builder()
                .status(200)
                .body(body.to_string())
                .build()
        });
    });
    let extra = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let account = client(&server);
    let error = account
        .personal()
        .cp(&[EntryRef::Id("old")], "/docs")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("标识已变更"));
    listing.assert_calls(2);
    extra.assert_calls(0);
}
