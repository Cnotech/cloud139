use crate::Cloud139;
use crate::config::Config;
use crate::error::ClientError;
use crate::services::directory::{
    list_children_for_test, list_tree_for_test, resolve_directory_for_test,
};
use httpmock::{Mock, prelude::*};
use serde_json::{Value, json};

fn config(server: &MockServer) -> Config {
    Config {
        personal_cloud_host: Some(server.base_url()),
        ..Config::default()
    }
}

fn list<'a>(server: &'a MockServer, parent: &str, items: Value) -> Mock<'a> {
    server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .json_body_includes(json!({"parentFileId": parent}).to_string());
        then.json_body(json!({"success": true, "data": {"items": items}}));
    })
}

#[tokio::test]
async fn directory_apis_resolve_and_list_the_same_tree() {
    let server = MockServer::start();
    let root = list(
        &server,
        "/",
        json!([
            {"fileId": "top", "name": "top.bin", "type": "file"},
            {"fileId": "docs", "name": "docs", "type": "folder"},
        ]),
    );
    let docs = list(
        &server,
        "docs",
        json!([{"fileId": "note", "name": "note.txt", "type": "file", "size": 4}]),
    );
    let config = config(&server);

    assert_eq!(
        resolve_directory_for_test(&config, "docs/").await.unwrap(),
        "docs"
    );
    let error = resolve_directory_for_test(&config, "/top.bin")
        .await
        .unwrap_err();
    assert!(
        matches!(error, ClientError {detail:crate::ClientErrorDetail::RemoteNotDirectory { path, .. }, ..} if path == "/top.bin")
    );

    let items = list_children_for_test(&config, "/docs").await.unwrap();
    assert_eq!(items.len(), 1);
    let entry = &items[0];
    assert_eq!(entry.name, "note.txt");
    assert_eq!(entry.id, "note");
    assert!(entry.is_file());
    assert_eq!(entry.size, Some(4));

    let entries = list_tree_for_test(&config, "/").await.unwrap();
    let entries: Vec<_> = entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry.entry.is_folder()))
        .collect();
    assert_eq!(
        entries,
        [
            ("/docs", true),
            ("/docs/note.txt", false),
            ("/top.bin", false)
        ]
    );
    root.assert_calls(4);
    docs.assert_calls(2);
}

#[tokio::test]
async fn single_mkdir_rejects_existing_or_missing_parents_without_creating() {
    let server = MockServer::start();
    let root = list(
        &server,
        "/",
        json!([{"fileId": "keep", "name": "keep", "type": "folder"}]),
    );
    let create = server.mock(|when, then| {
        when.method(POST).path("/file/create");
        then.status(500);
    });
    let config = config(&server);

    let error = Cloud139::new(config.clone())
        .unwrap()
        .personal()
        .mkdir("/keep")
        .await
        .unwrap_err();
    assert!(
        matches!(error, ClientError {detail:crate::ClientErrorDetail::DirectoryExists { path, .. }, ..} if path == "/keep")
    );
    let err = Cloud139::new(config.clone())
        .unwrap()
        .personal()
        .mkdir("/missing/child")
        .await
        .unwrap_err();
    assert!(err.is_not_found());
    assert_eq!(err.contexts().next(), Some("远程父目录 /missing"));
    root.assert_calls(2);
    create.assert_calls(0);
}

#[tokio::test]
async fn mkdir_fails_when_created_name_cannot_be_confirmed() {
    let server = MockServer::start();
    let root = list(&server, "/", json!([]));
    let create = server.mock(|when, then| {
        when.method(POST)
            .path("/file/create")
            .json_body_includes(r#"{"parentFileId":"/","name":"new","type":"folder"}"#);
        then.json_body(json!({"success": true}));
    });

    let error = Cloud139::new(config(&server))
        .unwrap()
        .personal()
        .mkdir("/new")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("创建后无法确认目录名称"));
    create.assert_calls(1);
    root.assert_calls(2);
}

#[tokio::test]
async fn transfer_rejects_duplicate_names_and_moves_into_the_source_parent() {
    let server = MockServer::start();
    let _root = list(
        &server,
        "/",
        json!([
            {"fileId": "left", "name": "left", "type": "folder"},
            {"fileId": "right", "name": "right", "type": "folder"},
            {"fileId": "dest", "name": "dest", "type": "folder"}
        ]),
    );
    let left = list(
        &server,
        "left",
        json!([{"fileId": "l", "name": "note.txt", "type": "file"}]),
    );
    let right = list(
        &server,
        "right",
        json!([{"fileId": "r", "name": "note.txt", "type": "file"}]),
    );
    let dest = list(&server, "dest", json!([]));
    let mutation = server.mock(|when, then| {
        when.method(POST).path_matches(r"^/file/batch(Copy|Move)$");
        then.status(500);
    });
    let account = Cloud139::new(config(&server)).unwrap();
    let cloud = account.personal();

    assert!(matches!(
        cloud.cp(&[], "/dest").await,
        Err(ClientError {
            detail: crate::ClientErrorDetail::NoSourceFiles,
            ..
        })
    ));
    let error = cloud
        .cp_with_options(
            &["/left/note.txt".into(), "/right/note.txt".into()],
            "/dest",
            crate::ConflictPolicy::AllowFileConflict,
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("多个源条目同名"), "{error}");
    let error = cloud
        .mv_with_options(
            &["/left/note.txt".into()],
            "/left",
            crate::ConflictPolicy::AllowFileConflict,
        )
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("远程源路径 /left/note.txt 已在目标目录 /left 中"),
        "{error}"
    );

    left.assert_calls(2);
    right.assert_calls(1);
    dest.assert_calls(1);
    mutation.assert_calls(0);
}
