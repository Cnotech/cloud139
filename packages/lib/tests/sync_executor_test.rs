use cloud139::{
    Cloud139, Config,
    sync::{SyncEndpoint, SyncOperation, SyncOptions, SyncPlanOptions, SyncRequest},
};
use httpmock::prelude::*;
use serde_json::json;
use tempfile::tempdir;

fn client(server: &MockServer) -> Cloud139 {
    let mut config = Config::default();
    config.personal_cloud_host = Some(server.base_url());
    Cloud139::new(config).unwrap()
}

#[tokio::test]
async fn sync_preview_reports_download_and_pruning_without_touching_files() {
    let server = MockServer::start();
    let listing = server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .json_body_includes(r#"{"parentFileId":"/"}"#);
        then.json_body(json!({"success": true, "data": {"items": [
            {"fileId":"new","name":"new.txt","type":"file","size":3}
        ]}}));
    });
    let download = server.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.status(500);
    });
    let local = tempdir().unwrap();
    let extra = local.path().join("extra.txt");
    std::fs::write(&extra, "keep").unwrap();
    let options = SyncOptions::default()
        .with_recursive(true)
        .with_dry_run(true)
        .with_jobs(1)
        .with_delete(true);
    let request = SyncRequest::new(
        SyncEndpoint::Cloud("/".into()),
        SyncEndpoint::Local(local.path().to_owned()),
        options,
    )
    .unwrap();
    let plan = client(&server)
        .personal()
        .plan_sync_with_options(request, SyncPlanOptions::default().with_path_details(true))
        .await
        .unwrap();
    let report = plan.execute().await.unwrap();

    assert!(report.dry_run);
    assert_eq!(
        (report.objects, report.downloaded, report.deleted),
        (1, 1, 1)
    );
    assert!(report.changes.is_empty());
    assert_eq!(report.plan.len(), 2);
    assert!(
        report
            .plan
            .iter()
            .any(|item| item.path == "new.txt" && item.action == SyncOperation::Download)
    );
    assert!(
        report
            .plan
            .iter()
            .any(|item| item.path == "extra.txt" && item.action == SyncOperation::Delete)
    );
    assert_eq!(std::fs::read(&extra).unwrap(), b"keep");
    assert!(!local.path().join("new.txt").exists());
    listing.assert_calls(1);
    download.assert_calls(0);
}

#[tokio::test]
async fn planned_download_reuses_scanned_id_and_preserves_cloud_mtime() {
    let server = MockServer::start();
    let listing = server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .json_body_includes(r#"{"parentFileId":"/"}"#);
        then.json_body(json!({"success": true, "data": {"items": [
            {"fileId":"note","name":"note.txt","type":"file","size":3,"updatedAt":"2024-01-01T00:00:00Z"}
        ]}}));
    });
    let link = server.mock(|when, then| {
        when.method(POST)
            .path("/file/getDownloadUrl")
            .json_body(json!({"fileId":"note"}));
        then.json_body(json!({"success": true, "data": {"url": server.url("/blob")}}));
    });
    let blob = server.mock(|when, then| {
        when.method(GET).path("/blob");
        then.body("abc");
    });
    let local = tempdir().unwrap();
    let local_abs = local.path().join("note.txt");
    let mtime = 1_704_067_200;
    let request = SyncRequest::new(
        SyncEndpoint::Cloud("/".into()),
        SyncEndpoint::Local(local.path().to_owned()),
        SyncOptions::default().with_jobs(1),
    )
    .unwrap();
    let plan = client(&server).personal().plan_sync(request).await.unwrap();
    listing.assert_calls(1);
    let summary = plan.execute().await.unwrap();

    assert_eq!(
        (summary.transferred(), summary.bytes, summary.failed()),
        (1, 3, 0)
    );
    assert_eq!(std::fs::read(&local_abs).unwrap(), b"abc");
    let metadata = std::fs::metadata(&local_abs).unwrap();
    assert_eq!(
        filetime::FileTime::from_last_modification_time(&metadata).unix_seconds(),
        mtime
    );
    listing.assert_calls(1);
    link.assert_calls(1);
    blob.assert_calls(1);
}

#[tokio::test]
async fn missing_local_upload_after_scan_preserves_cloud_objects() {
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"old","name":"missing.bin","type":"file","size":4},
            {"fileId":"other","name":"extra.bin","type":"file","size":2}
        ]}}));
    });
    let unexpected = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let tmp = tempdir().unwrap();
    let source = tmp.path().join("missing.bin");
    std::fs::write(&source, b"x").unwrap();
    let request = SyncRequest::new(
        SyncEndpoint::Local(tmp.path().to_owned()),
        SyncEndpoint::Cloud("/".into()),
        SyncOptions::default().with_delete(true),
    )
    .unwrap();
    let plan = client(&server).personal().plan_sync(request).await.unwrap();
    assert_eq!(plan.raw_actions().len(), 2);
    std::fs::remove_file(source).unwrap();
    let summary = plan.execute().await.unwrap();
    assert_eq!(
        (summary.failed(), summary.transferred(), summary.deleted),
        (1, 0, 0)
    );
    list.assert_calls(1);
    unexpected.assert_calls(0);
}

#[tokio::test]
async fn create_dir_preserves_new_local_file_and_continues_with_other_actions() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .json_body_includes(r#"{"parentFileId":"/"}"#);
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"a","name":"conflict","type":"folder"},
            {"fileId":"b","name":"empty","type":"folder"}
        ]}}));
    });
    server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    let dir = tempdir().unwrap();
    let request = SyncRequest::new(
        SyncEndpoint::Cloud("/".into()),
        SyncEndpoint::Local(dir.path().to_owned()),
        SyncOptions::default().with_recursive(true),
    )
    .unwrap();
    let plan = client(&server).personal().plan_sync(request).await.unwrap();
    let conflict_path = dir.path().join("conflict");
    std::fs::write(&conflict_path, b"I am a file").unwrap();
    let summary = plan.execute().await.unwrap();
    assert_eq!(std::fs::read(&conflict_path).unwrap(), b"I am a file");
    assert!(dir.path().join("empty").is_dir());
    assert_eq!(summary.created_dirs, 1);
    assert_eq!(summary.failed(), 1);
}

#[test]
fn sync_request_validates_concurrency_before_execution() {
    let request = |jobs| {
        SyncRequest::new(
            SyncEndpoint::Local("local".into()),
            SyncEndpoint::Cloud("/".into()),
            SyncOptions::default().with_jobs(jobs),
        )
    };
    assert!(request(32).is_ok());
    for jobs in [0, 33] {
        let error = request(jobs).err().expect("无效并发数不应创建同步请求");
        assert!(error.to_string().contains("1 和 32"));
    }
}

#[tokio::test]
async fn sync_transfer_and_completion_failures_never_delete_existing_file() {
    for transfer_fails in [true, false] {
        let server = MockServer::start();
        let local = tempfile::tempdir().unwrap();
        let source = local.path().join("old.bin");
        std::fs::write(&source, b"new").unwrap();
        let list = server.mock(|when, then| {
            when.method(POST).path("/file/list");
            then.json_body(json!({"success":true,"data":{"items":[{"fileId":"old","name":"old.bin","type":"file","size":4}]}}));
        });
        let detail = server.mock(|when, then| {
            when.method(POST).path("/file/get").json_body(json!({"fileId":"old"}));
            then.json_body(json!({"success":true,"data":{"fileId":"old","parentFileId":"/","name":"old.bin","type":"file","size":4}}));
        });
        let create = server.mock(|when, then| {
            when.method(POST).path("/file/create");
            then.json_body(json!({"success":true,"data":{"fileId":"new","uploadId":"upload","partInfos":[{"partNumber":1,"uploadUrl":server.url("/part")}]}}));
        });
        let urls = server.mock(|when, then| {
            when.method(POST).path("/file/getUploadUrl");
            then.json_body(json!({"success":true,"data":{"partInfos":[{"partNumber":1,"uploadUrl":server.url("/part")}]}}));
        });
        let part = server.mock(|when, then| {
            when.method(PUT).path("/part").body("new");
            then.status(if transfer_fails { 500 } else { 200 });
        });
        let complete = server.mock(|when, then| {
            when.method(POST).path("/file/complete");
            then.json_body(json!({"success":false,"code":"04010319","message":"权益不足"}));
        });
        let rename = server.mock(|when, then| {
            when.path("/file/update");
            then.status(500);
        });
        let trash = server.mock(|when, then| {
            when.path("/recyclebin/batchTrash");
            then.status(500);
        });
        let request = SyncRequest::new(
            SyncEndpoint::Local(source),
            SyncEndpoint::Cloud("/".into()),
            SyncOptions::default().with_jobs(1),
        )
        .unwrap();
        let summary = client(&server).personal().sync(request).await.unwrap();
        assert_eq!(summary.failed(), 1);
        assert_eq!(summary.transferred(), 0);
        list.assert_calls(2);
        detail.assert_calls(1);
        create.assert_calls(1);
        urls.assert_calls(0);
        part.assert_calls(1);
        complete.assert_calls(usize::from(!transfer_fails));
        rename.assert_calls(0);
        trash.assert_calls(0);
    }
}

#[tokio::test]
async fn planned_download_preserves_new_and_edited_files_and_stops_cleanup() {
    let server = MockServer::start();
    server.mock(|w, t| {
        w.path("/file/list");
        t.json_body(json!({"success":true,"data":{"items":[
            {"name":"a","fileId":"a","type":"file","size":3}
        ]}}));
    });
    server.mock(|w, t| {
        w.path("/file/getDownloadUrl");
        t.json_body(json!({"success":true,"data":{"url":server.url("/blob")}}));
    });
    server.mock(|w, t| {
        w.path("/blob");
        t.body("abc");
    });
    for initial in [None, Some("original")] {
        let dir = tempdir().unwrap();
        let target = dir.path().join("a");
        if let Some(data) = initial {
            std::fs::write(&target, data).unwrap();
        }
        let extra = dir.path().join("extra");
        std::fs::write(&extra, "keep").unwrap();
        let req = SyncRequest::new(
            SyncEndpoint::Cloud("/".into()),
            SyncEndpoint::Local(dir.path().into()),
            SyncOptions::default().with_delete(true),
        )
        .unwrap();
        let plan = client(&server).personal().plan_sync(req).await.unwrap();
        std::fs::write(&target, "modified").unwrap();
        let outcome = plan.execute().await.unwrap();
        assert_eq!(outcome.failed(), 1);
        assert_eq!(
            outcome.failures[0].kind,
            if initial.is_some() {
                cloud139::ClientErrorKind::EntryChanged
            } else {
                cloud139::ClientErrorKind::FileConflict
            }
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"modified");
        assert!(extra.exists());
    }
}

#[tokio::test]
async fn managed_local_changes_require_permission_and_stop_on_receipt_failure() {
    use cloud139::{
        ClientError,
        execution::{Event, Step},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let server = MockServer::start();
    server.mock(|w, t| {
        w.path("/file/list");
        t.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    for refuse_receipt in [false, true] {
        let dir = tempdir().unwrap();
        for file in ["a", "b"] {
            std::fs::write(dir.path().join(file), "keep").unwrap();
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let events = calls.clone();
        let managed = client(&server).with_managed_execution(move |event| {
            events.fetch_add(1, Ordering::SeqCst);
            if refuse_receipt && matches!(event, Event::Intent(Step::RemoveLocal { .. })) {
                Ok(())
            } else {
                Err(ClientError::new(
                    cloud139::ClientErrorDetail::OperationCancelled,
                ))
            }
        });
        let req = SyncRequest::new(
            SyncEndpoint::Cloud("/".into()),
            SyncEndpoint::Local(dir.path().into()),
            SyncOptions::default().with_delete(true),
        )
        .unwrap();
        let outcome = managed.personal().sync(req).await.unwrap();
        assert!(!outcome.is_success());
        assert_eq!(outcome.unexecuted, 1);
        assert_eq!(
            outcome.failures[0].kind,
            if refuse_receipt {
                cloud139::ClientErrorKind::OutcomeUnknown
            } else {
                cloud139::ClientErrorKind::Cancelled
            }
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1 + usize::from(refuse_receipt)
        );
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            2 - usize::from(refuse_receipt)
        );
    }
    let dir = tempdir().unwrap();
    let dst = dir.path().join("parent/child");
    let managed = client(&server).with_managed_execution(|_| {
        Err(ClientError::new(
            cloud139::ClientErrorDetail::OperationCancelled,
        ))
    });
    let opts = cloud139::download::DownloadOptions::default()
        .with_exact_path(&dst)
        .with_recursive(true);
    assert!(
        managed
            .personal()
            .download_with_options("/", opts)
            .await
            .is_err()
    );
    assert!(!dir.path().join("parent").exists());
}

#[tokio::test]
async fn directory_replacement_requires_separate_consent_even_with_delete() {
    let s = MockServer::start();
    s.mock(|w, t| {
        w.path("/file/list")
            .json_body_includes(r#"{"parentFileId":"/"}"#);
        t.json_body(
            json!({"success":true,"data":{"items":[{"name":"d","fileId":"dir","type":"folder"}]}}),
        );
    });
    s.mock(|w,t|{w.path("/file/list");t.json_body(json!({"success":true,"data":{"items":[{"name":"child","fileId":"child","type":"file","size":1}]}}));});
    let local = tempdir().unwrap();
    std::fs::write(local.path().join("d"), "x").unwrap();
    for delete in [false, true] {
        let request = SyncRequest::new(
            SyncEndpoint::Local(local.path().into()),
            SyncEndpoint::Cloud("/".into()),
            SyncOptions::default()
                .with_delete(delete)
                .with_recursive(true),
        )
        .unwrap();
        let plan = client(&s).personal().plan_sync(request).await.unwrap();
        assert!(plan.has_conflicts());
        assert!(plan.preview_report().plan.is_empty());
        assert_eq!(plan.execute().await.unwrap().failed(), 1);
    }
}

#[tokio::test]
async fn replacement_counts_are_independent_of_path_tracking() {
    let s = MockServer::start();
    for (parent, items) in [
        ("/", json!([{"name":"d","fileId":"dir","type":"folder"}])),
        (
            "dir",
            json!([{"name":"child","fileId":"child","type":"file","size":1},{"name":"empty","fileId":"sub","type":"folder"}]),
        ),
        ("sub", json!([])),
    ] {
        s.mock(|w, t| {
            w.path("/file/list")
                .json_body_includes(json!({"parentFileId":parent}).to_string());
            t.json_body(json!({"success":true,"data":{"items":items}}));
        });
    }
    let local = tempdir().unwrap();
    std::fs::write(local.path().join("d"), "x").unwrap();
    for track in [false, true] {
        let req = SyncRequest::new(
            SyncEndpoint::Local(local.path().into()),
            SyncEndpoint::Cloud("/".into()),
            SyncOptions::default()
                .with_recursive(true)
                .with_replace_directories(true)
                .with_dry_run(true),
        )
        .unwrap();
        let plan = client(&s)
            .personal()
            .plan_sync_with_options(req, SyncPlanOptions::default().with_path_details(track))
            .await
            .unwrap();
        assert_eq!(
            plan.replacement_descendants().collect::<Vec<_>>(),
            ["d/child", "d/empty"]
        );
        assert_eq!(plan.preview_actions().count(), 1);
        let preview = plan.preview_report();
        let outcome = plan.execute().await.unwrap();
        for result in [&preview, &outcome] {
            assert!(result.is_success());
            assert_eq!(
                (
                    result.uploaded,
                    result.deleted,
                    result.deleted_dirs,
                    result.replaced_dirs,
                    result.bytes
                ),
                (1, 1, 2, 1, 1)
            );
            assert_eq!(result.plan.len(), if result.track_paths { 4 } else { 0 });
        }
        assert_eq!(outcome.track_paths, track);
    }
}

#[tokio::test]
async fn sync_refuses_partial_duplicate_or_moved_batch_details_before_rename() {
    let old = json!({"fileId":"old","parentFileId":"/","name":"old.bin","type":"file","size":4});
    let staged =
        json!({"fileId":"new","parentFileId":"/","name":"temporary","type":"file","size":3});
    let row =
        |item: &serde_json::Value| json!({"fileId":item["fileId"],"errCode":"0000","srcFile":item});
    let mut moved = old.clone();
    moved["parentFileId"] = json!("elsewhere");
    for rows in [
        vec![row(&staged)],
        vec![row(&staged), row(&staged)],
        vec![row(&staged), row(&moved)],
    ] {
        let server = MockServer::start();
        let local = tempdir().unwrap();
        let source = local.path().join("old.bin");
        std::fs::write(&source, b"new").unwrap();
        server.mock(|when, then| {
            when.path("/file/list");
            then.json_body(json!({"success":true,"data":{"items":[old]}}));
        });
        server.mock(|when, then| {
            when.path("/file/get").json_body(json!({"fileId":"old"}));
            then.json_body(json!({"success":true,"data":old}));
        });
        server.mock(|when, then| {
            when.path("/file/create");
            then.json_body(json!({"success":true,"data":{"fileId":"new","fileName":"temporary","exist":true,"partInfos":[]}}));
        });
        let batch = server.mock(|when, then| {
            when.path("/file/batchGet")
                .json_body(json!({"fileIds":["new","old"]}));
            then.json_body(json!({"success":true,"data":{"batchFileResults":rows}}));
        });
        let rename = server.mock(|when, then| {
            when.path("/file/update");
            then.status(500);
        });
        let request = SyncRequest::new(
            SyncEndpoint::Local(source),
            SyncEndpoint::Cloud("/".into()),
            SyncOptions::default(),
        )
        .unwrap();
        let summary = client(&server).personal().sync(request).await.unwrap();
        assert_eq!(summary.failed(), 1);
        batch.assert_calls(1);
        rename.assert_calls(0);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn sync_file_busy_blocks_cleaning_and_rechecks_after_unlock() {
    let server = MockServer::start();
    server.mock(|w,t|{w.path("/file/list");t.json_body(json!({"success":true,"data":{"items":[{"name":"a","fileId":"a","type":"file","size":3},{"name":"old","fileId":"old","type":"file","size":2}]}}));});
    let dir = tempdir().unwrap();
    let path = dir.path().join("a");
    std::fs::write(&path, b"abc").unwrap();
    let f = std::fs::File::open(&path).unwrap();
    fs2::FileExt::try_lock_exclusive(&f).unwrap();
    let sync = |options| {
        SyncRequest::new(
            SyncEndpoint::Local(dir.path().into()),
            SyncEndpoint::Cloud("/".into()),
            options,
        )
        .unwrap()
    };
    let drive = client(&server);
    let report = drive
        .personal()
        .sync(sync(SyncOptions::default().with_delete(true).with_wait(0)))
        .await
        .unwrap();
    assert_eq!(report.failures[0].kind, cloud139::ClientErrorKind::FileBusy);
    assert_eq!(report.skipped, 0);
    assert_eq!(report.deleted, 0);
    let plan = drive
        .personal()
        .plan_sync(sync(SyncOptions::default().with_wait(2)))
        .await
        .unwrap();
    assert_eq!(plan.deferred().count(), 1);
    let release = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        drop(f);
    });
    let report = plan.execute().await.unwrap();
    release.await.unwrap();
    assert!(report.is_success(), "{report:?}");
    assert_eq!(report.skipped, 1);
}
