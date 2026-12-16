use cloud139::Cloud139;
use cloud139::config::Config;
use cloud139::progress::{Progress, TransferProgress};
use cloud139::sync::{SyncEndpoint, SyncOptions, SyncPlanOptions, SyncRequest};
use httpmock::prelude::*;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct FileProgress {
    bytes: AtomicU64,
    confirmed: AtomicU64,
    finished: AtomicU64,
}

impl TransferProgress for FileProgress {
    fn reset(&self) {
        self.bytes.store(0, Ordering::Relaxed);
    }

    fn set_length(&self, _: u64) {}

    fn inc(&self, bytes: u64) {
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    fn confirm(&self, bytes: u64) {
        self.confirmed.fetch_add(bytes, Ordering::Relaxed);
    }

    fn finish(&self) {
        self.finished.fetch_add(1, Ordering::Relaxed);
    }

    fn fail(&self) {
        panic!("传输应成功");
    }
}

#[tokio::test]
async fn one_progress_factory_serves_upload_download_and_sync() -> anyhow::Result<()> {
    let server = MockServer::start();
    let listing = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success": true, "data": {"items": [
            {"fileId":"remote-id","name":"remote.bin","type":"file","size":4}
        ], "nextPageCursor":""}}));
    });
    let create = server.mock(|when, then| {
        when.method(POST).path("/file/create");
        then.json_body(json!({"success": true, "data": {
            "fileId": "upload-id", "fileName": "upload.bin", "uploadId": "pending-upload",
            "partInfos": [{"partNumber": 1, "uploadUrl": server.url("/upload")}]
        }}));
    });
    let upload = server.mock(|when, then| {
        when.method(PUT).path("/upload").body("data");
        then.status(200);
    });
    let finish = server.mock(|when, then| {
        when.method(POST).path("/file/complete");
        then.json_body(json!({"success": true}));
    });
    let download_link = server.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.json_body(json!({"success": true, "data": {
            "url": server.url("/download"), "fileName": "remote.bin"
        }}));
    });
    let download = server.mock(|when, then| {
        when.method(GET).path("/download");
        then.body("data");
    });
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("upload.bin");
    std::fs::write(&source, b"data")?;
    let saved = temp.path().join("download.bin");
    let sync_dest = temp.path().join("sync");
    std::fs::create_dir(&sync_dest)?;

    let files = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&files);
    let client = Cloud139::new({
        let mut cfg = Config::default();
        cfg.account = "13800138000".into();
        cfg.authorization = "test-authorization".into();
        cfg.personal_cloud_host = Some(server.base_url());
        cfg
    })?
    .with_progress(move |path, size| {
        let progress = Arc::new(FileProgress::default());
        record
            .lock()
            .unwrap()
            .push((path.to_owned(), size, Arc::clone(&progress)));
        Some(progress as Progress)
    });
    let cloud = client.personal();

    cloud.upload(&source, "/").await?;
    cloud.download("/remote.bin", &saved).await?;
    assert_eq!(cloud.list("/").await?.items[0].name, "remote.bin");
    assert_eq!(files.lock().unwrap().len(), 2, "列表不会创建进度对象");

    let options = SyncOptions::default();
    let request = SyncRequest::new(
        SyncEndpoint::Cloud("/".into()),
        SyncEndpoint::Local(sync_dest.clone()),
        options,
    )?;
    let plan = cloud
        .plan_sync_with_options(request, SyncPlanOptions::with_path_details())
        .await?;
    drop(client);
    assert_eq!(plan.execute().await?.failed(), 0);
    assert_eq!(std::fs::read(saved)?, b"data");
    assert_eq!(std::fs::read(sync_dest.join("remote.bin"))?, b"data");

    let files = files.lock().unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(files[0].0, "upload.bin");
    assert_eq!(files[1].0, "/remote.bin");
    assert_eq!(files[2].0, "remote.bin");
    assert_eq!(files[0].2.confirmed.load(Ordering::Relaxed), 4);
    for (path, size, progress) in files.iter() {
        assert_eq!(*size, 4);
        assert_eq!(progress.bytes.load(Ordering::Relaxed), 4);
        assert_eq!(
            progress.finished.load(Ordering::Relaxed),
            1,
            "应只结束一次，文件 {path}"
        );
    }
    assert!(listing.calls() > 0);
    create.assert_calls(1);
    upload.assert_calls(1);
    finish.assert_calls(1);
    download_link.assert_calls(2);
    download.assert_calls(2);
    Ok(())
}

#[tokio::test]
async fn failed_operations_notify_retained_progress_observers() -> anyhow::Result<()> {
    let server = MockServer::start();
    let _list = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success": true, "data": {"items": [
            {"fileId":"remote-id","name":"same.bin","type":"file","size":4}
        ], "nextPageCursor":""}}));
    });
    let _link = server.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.json_body(json!({"success": false, "message": "test error"}));
    });
    #[derive(Default)]
    struct Observed(AtomicU64);
    impl TransferProgress for Observed {
        fn reset(&self) {}
        fn set_length(&self, _: u64) {}
        fn inc(&self, _: u64) {}
        fn finish(&self) {}
        fn fail(&self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let observers = Arc::new(Mutex::new(Vec::new()));
    let retained = observers.clone();
    let client = Cloud139::new({
        let mut cfg = Config::default();
        cfg.account = "13800138000".into();
        cfg.authorization = "test-authorization".into();
        cfg.personal_cloud_host = Some(server.base_url());
        cfg
    })?
    .with_progress(move |_, _| {
        let observer = Arc::new(Observed::default());
        retained.lock().unwrap().push(observer.clone());
        Some(observer as Progress)
    });
    let cloud = client.personal();
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("same.bin");
    std::fs::write(&path, b"data")?;
    let upload = cloud.upload(path.to_str().unwrap(), "/").await;
    let download = cloud.download("/same.bin", path.to_str().unwrap()).await;
    assert!(upload.is_err() && download.is_err());
    let observers = observers.lock().unwrap();
    assert_eq!(observers.len(), 2);
    let failures: Vec<u64> = observers
        .iter()
        .map(|p| p.0.load(Ordering::Relaxed))
        .collect();
    assert_eq!(failures, vec![1, 1], "上传和下载失败都应通知归属宿主的对象");
    Ok(())
}
