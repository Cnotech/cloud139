use cloud139::sync::{
    SyncAction, SyncEndpoint, SyncOptions, SyncOutcome, SyncPlanOptions, SyncRequest, SyncTarget,
};
use cloud139::{ClientError, Cloud139, Config, DownloadOptions, RemoveOptions, UploadOptions};
use httpmock::{Mock, prelude::*};
use serde_json::{Value, json};
use std::fs;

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

#[tokio::test]
async fn malformed_credentials_are_rejected_before_sending_request() {
    let server = MockServer::start();
    let requests = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let cloud = Cloud139::new(Config {
        authorization: "fixture-token\n".into(),
        personal_cloud_host: Some(server.base_url()),
        ..Config::default()
    })
    .unwrap();

    let error = cloud.list("/").await.unwrap_err();

    assert!(matches!(error, ClientError::InvalidHeader(_)));
    assert!(!error.to_string().contains("fixture-token"));
    requests.assert_calls(0);
}

#[tokio::test]
async fn sync_executes_the_default_plan_and_reports_downloaded_bytes() {
    let server = MockServer::start();
    let root = listing(
        &server,
        "/",
        json!([{"fileId":"note","name":"note.txt","type":"file","size":4}]),
    );
    let link = server.mock(|when, then| {
        when.method(POST)
            .path("/file/getDownloadUrl")
            .json_body(json!({"fileId":"note"}));
        then.json_body(json!({"success":true,"data":{"url":server.url("/content")}}));
    });
    let content = server.mock(|when, then| {
        when.method(GET).path("/content");
        then.body("note");
    });
    let local = tempfile::tempdir().unwrap();
    let request = SyncRequest::new(
        SyncEndpoint::Cloud("/".into()),
        SyncEndpoint::Local(local.path().to_owned()),
        SyncOptions::default(),
    )
    .unwrap();

    let outcome = client(&server).sync(request).await.unwrap();

    let SyncOutcome::Summary(summary) = outcome else {
        panic!("默认同步应返回汇总");
    };
    assert_eq!(
        (summary.transferred, summary.bytes, summary.failed),
        (1, 4, 0)
    );
    assert_eq!(fs::read(local.path().join("note.txt")).unwrap(), b"note");
    root.assert_calls(1);
    link.assert_calls(1);
    content.assert_calls(1);
}

#[tokio::test]
async fn default_move_rejects_a_conflict_and_recursive_remove_requires_opt_in() {
    let server = MockServer::start();
    let root = listing(
        &server,
        "/",
        json!([
            {"fileId":"source","name":"note.txt","type":"file"},
            {"fileId":"dest","name":"docs","type":"folder"}
        ]),
    );
    let target = listing(
        &server,
        "dest",
        json!([{"fileId":"existing","name":"note.txt","type":"file"}]),
    );
    let move_request = server.mock(|when, then| {
        when.method(POST).path("/file/batchMove");
        then.status(500);
    });
    let trash = server.mock(|when, then| {
        when.method(POST)
            .path("/recyclebin/batchTrash")
            .json_body(json!({"fileIds":["dest"]}));
        then.json_body(json!({"success":true,"data":{"results":[{"success":true}]}}));
    });
    let cloud = client(&server);

    assert!(matches!(
        cloud.move_entries(&["/note.txt".into()], "/docs").await,
        Err(ClientError::ForceRequired)
    ));
    assert!(matches!(
        cloud.remove("/docs").await,
        Err(ClientError::RecursiveRemoveRequired)
    ));
    move_request.assert_calls(0);
    trash.assert_calls(0);

    cloud
        .remove_with_options("/docs", RemoveOptions::recursive())
        .await
        .unwrap();
    root.assert_calls(3);
    target.assert_calls(1);
    trash.assert_calls(1);
}

#[tokio::test]
async fn local_preflight_and_empty_upload_finish_before_sending_requests() {
    let server = MockServer::start();
    let requests = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let cloud = client(&server);
    let local = tempfile::tempdir().unwrap();
    let missing = local.path().join("missing.txt");

    assert!(matches!(
        cloud.upload(&missing, "/").await,
        Err(ClientError::FileNotFound)
    ));
    assert!(matches!(
        cloud.download("/", &missing).await,
        Err(ClientError::UnsupportedDownloadDirectory)
    ));
    assert!(!missing.exists());
    let mut options = UploadOptions::default();
    options.contents_only = true;
    cloud
        .upload_with_options(local.path(), "/", options)
        .await
        .unwrap();
    requests.assert_calls(0);
}

#[tokio::test]
async fn exact_file_destination_rejects_an_existing_directory_without_reading_content() {
    let server = MockServer::start();
    let root = listing(
        &server,
        "/",
        json!([{"fileId":"note","name":"note.txt","type":"file","size":4}]),
    );
    let link = server.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.json_body(json!({"success":true,"data":{"url":server.url("/content")}}));
    });
    let content = server.mock(|when, then| {
        when.method(GET).path("/content");
        then.body("note");
    });
    let local = tempfile::tempdir().unwrap();
    let original = local.path().join("keep.txt");
    fs::write(&original, b"keep").unwrap();

    let error = client(&server)
        .download_with_options("/note.txt", DownloadOptions::to_path(local.path()))
        .await
        .unwrap_err();

    assert!(error.to_string().contains("本地目标不是可写的普通文件"));
    assert_eq!(fs::read(original).unwrap(), b"keep");
    assert_eq!(fs::read_dir(local.path()).unwrap().count(), 1);
    root.assert_calls(1);
    link.assert_calls(1);
    content.assert_calls(0);
}

#[tokio::test]
async fn reserved_sync_names_report_conflicts_and_prevent_remote_cleanup() {
    let server = MockServer::start();
    let reserved_name = ".cloud139-upload-fixture";
    let root = listing(
        &server,
        "/",
        json!([
            {"fileId":"staged","name":reserved_name,"type":"file"},
            {"fileId":"extra","name":"extra.txt","type":"file"}
        ]),
    );
    let writes = server.mock(|when, then| {
        when.method(POST)
            .path_matches("^/(file/(create|update)|recyclebin/)");
        then.status(500);
    });
    let local = tempfile::tempdir().unwrap();
    fs::write(local.path().join(reserved_name), b"source").unwrap();
    let cloud = client(&server);
    for (verify, dry_run) in [(false, true), (true, false)] {
        let mut options = SyncOptions::default();
        options.jobs = 1;
        options.verify = verify;
        options.dry_run = dry_run;
        options.delete = true;
        let request = SyncRequest::new(
            SyncEndpoint::Local(local.path().to_owned()),
            SyncEndpoint::Cloud("/".into()),
            options,
        )
        .unwrap();
        let outcome = cloud
            .plan_sync_with_options(request, SyncPlanOptions::with_path_details())
            .await
            .unwrap()
            .execute()
            .await
            .unwrap();
        let SyncOutcome::Report(report) = outcome else {
            panic!("路径明细应生成报告");
        };
        assert_eq!(report.deleted, 0);
        assert!(report.changes.is_empty());
        assert!(report.plan.is_empty());
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.failures[0].path, reserved_name);
        assert!(report.failures[0].error.contains("名称保留"));
    }
    root.assert_calls(2);
    writes.assert_calls(0);
}

#[tokio::test]
async fn sync_keeps_local_file_replaced_after_delete_plan_was_created() {
    let server = MockServer::start();
    let root = listing(&server, "/", json!([]));
    let local = tempfile::tempdir().unwrap();
    let target = local.path().join("extra.txt");
    let original = local.path().join("original");
    fs::write(&target, b"old").unwrap();
    let mut options = SyncOptions::default();
    options.delete = true;
    let request = SyncRequest::new(
        SyncEndpoint::Cloud("/".into()),
        SyncEndpoint::Local(local.path().to_owned()),
        options,
    )
    .unwrap();
    let plan = client(&server)
        .plan_sync_with_options(request, SyncPlanOptions::with_path_details())
        .await
        .unwrap();
    assert!(matches!(
        plan.actions(),
        [SyncAction::Delete { rel_path, .. }] if rel_path == "extra.txt"
    ));
    fs::rename(&target, &original).unwrap();
    fs::write(&target, b"new content").unwrap();

    let SyncOutcome::Report(report) = plan.execute().await.unwrap() else {
        panic!("路径明细应生成报告");
    };
    assert_eq!(report.deleted, 0);
    assert!(report.changes.is_empty());
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].path, "extra.txt");
    assert!(report.failures[0].error.contains("本地条目在扫描后已变更"));
    assert_eq!(fs::read(target).unwrap(), b"new content");
    assert_eq!(fs::read(original).unwrap(), b"old");
    root.assert_calls(1);
}

#[tokio::test]
async fn sync_keeps_remote_directory_that_gained_a_file_after_scan() {
    let server = MockServer::start();
    let root = listing(
        &server,
        "/",
        json!([{"fileId":"orphan","name":"orphan","type":"folder"}]),
    );
    let mut original = listing(&server, "orphan", json!([]));
    let trash = server.mock(|when, then| {
        when.method(POST).path("/recyclebin/batchTrash");
        then.status(500);
    });
    let local = tempfile::tempdir().unwrap();
    let mut options = SyncOptions::default();
    options.recursive = true;
    options.delete = true;
    let request = SyncRequest::new(
        SyncEndpoint::Local(local.path().to_owned()),
        SyncEndpoint::Cloud("/".into()),
        options,
    )
    .unwrap();
    let plan = client(&server)
        .plan_sync_with_options(request, SyncPlanOptions::with_path_details())
        .await
        .unwrap();
    assert!(matches!(
        plan.actions(),
        [SyncAction::Delete { target: SyncTarget::Cloud, rel_path, .. }] if rel_path == "orphan"
    ));
    original.assert_calls(1);
    original.delete();
    let changed = listing(
        &server,
        "orphan",
        json!([{"fileId":"added","name":"new.txt","type":"file"}]),
    );

    let SyncOutcome::Report(report) = plan.execute().await.unwrap() else {
        panic!("路径明细应生成报告");
    };
    assert_eq!(report.deleted, 0);
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].path, "orphan");
    assert!(report.failures[0].error.contains("仍有内容，保留目录"));
    root.assert_calls(1);
    changed.assert_calls(1);
    trash.assert_calls(0);
}

#[tokio::test]
async fn sync_preserves_directory_created_at_download_destination_after_scan() {
    let server = MockServer::start();
    let root = listing(
        &server,
        "/",
        json!([{"fileId":"note","name":"note.txt","type":"file","size":4}]),
    );
    let link = server.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.status(500);
    });
    let local = tempfile::tempdir().unwrap();
    let request = SyncRequest::new(
        SyncEndpoint::Cloud("/".into()),
        SyncEndpoint::Local(local.path().to_owned()),
        SyncOptions::default(),
    )
    .unwrap();
    let plan = client(&server)
        .plan_sync_with_options(request, SyncPlanOptions::with_path_details())
        .await
        .unwrap();
    assert!(matches!(
        plan.actions(),
        [SyncAction::Download { rel_path, .. }] if rel_path == "note.txt"
    ));
    let target = local.path().join("note.txt");
    fs::create_dir(&target).unwrap();
    let keep = target.join("keep.txt");
    fs::write(&keep, b"keep").unwrap();

    let SyncOutcome::Report(report) = plan.execute().await.unwrap() else {
        panic!("路径明细应生成报告");
    };
    assert_eq!(report.downloaded, 0);
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].path, "note.txt");
    assert!(report.failures[0].error.contains("本地同名目录阻止下载"));
    assert_eq!(fs::read(keep).unwrap(), b"keep");
    root.assert_calls(1);
    link.assert_calls(0);
}
