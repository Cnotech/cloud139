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
            Err(ClientError {
                detail: cloud139::ClientErrorDetail::CannotOperateOnRoot,
                ..
            })
        ));
        let entry = cloud.metadata(root).await.unwrap();
        assert!(entry.is_root() && entry.is_folder());
        assert_eq!(cloud.resolve_id(&entry).await.unwrap(), "/");
        assert!(matches!(
            cloud.open_file(root).await,
            Err(ClientError {
                detail: cloud139::ClientErrorDetail::CannotOperateOnRoot,
                ..
            })
        ));
        assert!(matches!(
            cloud
                .remove_with_options(root, RemoveOptions::default().with_recursive(true))
                .await,
            Err(ClientError {
                detail: cloud139::ClientErrorDetail::CannotOperateOnRoot,
                ..
            })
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
    assert_eq!(result.path.as_deref(), Some("/dir"));
    assert_eq!(result.items[0].path.as_deref(), Some("/dir/a"));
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
    root.assert_calls(2);
    children.assert_calls(1);
    link.assert_calls(4);
    blob.assert_calls(1);
    range.assert_calls(1);
    let path = String::from("/dir/./a");
    assert_eq!(cloud.resolve_id(&path).await.unwrap(), id);
    root.assert_calls(3);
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
    assert_eq!(cloud.locate_entry("f").await.unwrap(), "/docs/note");
    let file = cloud.metadata("/docs/note").await.unwrap();
    assert_eq!(file.path.as_deref(), Some("/docs/note"));
    assert_eq!(file.name, "note");
    assert_eq!(file.size, Some(12));
    let pending = cloud
        .prepare_remove(&file, Default::default())
        .await
        .unwrap();
    assert_eq!(pending.path(), "/docs/note");
    assert!(!pending.is_directory());
    assert!(matches!(
        cloud
            .remove(EntryRef::Located {
                path: "/docs",
                id: "dir"
            })
            .await,
        Err(ClientError {
            detail: cloud139::ClientErrorDetail::RecursiveRemoveRequired,
            ..
        })
    ));
    let dir = cloud
        .prepare_remove(
            EntryRef::Located {
                path: "/docs",
                id: "dir",
            },
            RemoveOptions::default().with_recursive(true),
        )
        .await
        .unwrap();
    assert_eq!(dir.path(), "/docs");
    assert!(dir.is_directory());
    root.assert_calls(5);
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
    let a = EntryRef::Located {
        path: "/a.txt",
        id: "a",
    };
    let dir = EntryRef::Located {
        path: "/docs",
        id: "d",
    };
    assert!(cloud.rename(a, "b.txt").await.is_err());
    assert!(
        !cloud
            .rename_with_options(a, "a.txt", Default::default())
            .await
            .unwrap()
    );
    assert!(cloud.rename(a, "new").await.unwrap());
    assert!(
        cloud
            .mv(
                &[dir],
                EntryRef::Located {
                    path: "/docs/sub",
                    id: "child"
                }
            )
            .await
            .is_err()
    );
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
    let id = EntryRef::Located {
        path: "/docs",
        id: "d",
    };
    let tree = cloud.list_recursive(id).await.unwrap();
    assert_eq!(tree[0].path.as_deref(), Some("/docs"));
    assert_eq!(tree[0].items[0].id, "empty");
    assert_eq!(tree[1].path.as_deref(), Some("/docs/empty"));
    let dir = tempfile::tempdir().unwrap();
    let options = cloud139::download::DownloadOptions::default()
        .with_exact_path(dir.path())
        .with_recursive(true);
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
    let account = allowing(&server);
    let error = account
        .personal()
        .cp(&[EntryRef::Id("old")], EntryRef::Id("d"))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), cloud139::ClientErrorKind::EntryChanged);
    listing.assert_calls(2);
    extra.assert_calls(0);
}

#[tokio::test]
async fn missing_paths_never_trigger_an_implicit_lookup() {
    let server = MockServer::start();
    let requests = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let account = client(&server);
    let drive = account.personal();
    let id = EntryRef::Id("unknown");
    assert_eq!(
        drive.metadata(id).await.unwrap_err().kind(),
        cloud139::ClientErrorKind::PathRequired
    );
    assert!(drive.list_recursive(id).await.is_err());
    assert!(drive.rename(id, "other").await.is_err());
    assert!(drive.mv(&[id], "/").await.is_err());
    assert!(drive.remove(id).await.is_err());
    assert!(drive.search("name", id).await.is_err());
    requests.assert_calls(0);
}

fn allowing(server: &MockServer) -> Cloud139 {
    let mut config = Config::default();
    config.personal_cloud_host = Some(server.base_url());
    Cloud139::builder(config)
        .id_lookup_policy(cloud139::IdLookupPolicy::Allow)
        .build()
        .unwrap()
}

#[tokio::test]
async fn enabled_lookup_reuses_metadata_and_batches_all_missing_paths() {
    let server = MockServer::start();
    let root = list(
        &server,
        "/",
        json!([
            {"fileId":"a","name":"a","type":"file"},
            {"fileId":"b","name":"b","type":"file"},
            {"fileId":"d","name":"docs","type":"folder"}
        ]),
    );
    let children = list(&server, "d", json!([]));
    let account = allowing(&server).clone();
    let drive = account.personal();
    let a = EntryRef::Id("a");
    assert_eq!(drive.metadata(a).await.unwrap().path.as_deref(), Some("/a"));
    root.assert_calls(1);
    let err = drive
        .mv(&[a, EntryRef::Id("b"), a], EntryRef::Id("d"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("同名"), "{err}");
    root.assert_calls(3);
    children.assert_calls(1);
}

#[tokio::test]
async fn lookup_limits_are_distinct_from_missing_entries() {
    let server = MockServer::start();
    let folder = json!([{"fileId":"d","name":"d","type":"folder"}]);
    list(&server, "/", folder.clone());
    list(&server, "d", folder);
    let error = allowing(&server)
        .personal()
        .metadata(EntryRef::Id("absent"))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), cloud139::ClientErrorKind::LookupLimitExceeded);
}

/// 对应 mv 的公开示例。移动后原路径消失，下一次复制必须从新目录解析。
#[tokio::test]
async fn move_then_copy_uses_the_moved_path() {
    let server = MockServer::start();
    let a = json!({"fileId":"a","name":"a.txt","type":"file"});
    let b = json!({"fileId":"file-id","name":"b.txt","type":"file"});
    let archive = json!({"fileId":"archive","name":"archive","type":"folder"});
    let backup = json!({"fileId":"backup","name":"backup","type":"folder"});
    let mut root = list(&server, "/", json!([a, b, archive, backup]));
    let mut empty = list(&server, "archive", json!([]));
    list(&server, "backup", json!([]));
    let moved = server.mock(|when, then| {
        when.path("/file/batchMove")
            .json_body(json!({"fileIds":["a","file-id"],"toParentFileId":"archive"}));
        then.json_body(json!({"success":true,"data":{"taskId":"move"}}));
    });
    let copied = server.mock(|when, then| {
        when.path("/file/batchCopy")
            .json_body(json!({"fileIds":["file-id"],"toParentFileId":"backup"}));
        then.json_body(json!({"success":true,"data":{"taskId":"copy"}}));
    });
    for (task, ids) in [("move", vec!["a", "file-id"]), ("copy", vec!["file-id"])] {
        server.mock(|when,then|{
            when.path("/task/get").json_body(json!({"taskId":task}));
            let items:Vec<_>=ids.iter().map(|id|json!({"fileId":id,"errCode":"0000"})).collect();
            then.json_body(json!({"success":true,"data":{"taskInfo":{"taskId":task,"status":"Succeed","progress":100},"batchFileResults":items}}));
        });
    }
    let account = client(&server);
    let drive = account.personal();
    drive
        .mv(
            &[
                "/a.txt".into(),
                EntryRef::Located {
                    path: "/b.txt",
                    id: "file-id",
                },
            ],
            "/archive",
        )
        .await
        .unwrap();
    moved.assert_calls(1);
    root.delete();
    empty.delete();
    list(&server, "/", json!([archive, backup]));
    list(&server, "archive", json!([a, b]));
    assert_eq!(
        drive.metadata("/b.txt").await.unwrap_err().kind(),
        cloud139::ClientErrorKind::NotFound
    );
    drive
        .cp_with_options(
            &["/archive/b.txt".into()],
            "/backup",
            cloud139::ConflictPolicy::AllowFileConflict,
        )
        .await
        .unwrap();
    copied.assert_calls(1);
}
