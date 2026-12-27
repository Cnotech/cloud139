use cloud139::progress::{Progress, TransferProgress};
use cloud139::sync::{SyncEndpoint, SyncOptions, SyncPlanOptions, SyncRequest};
use cloud139::{Cloud139, Config, download::DownloadOptions};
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
        when.method(POST).path_matches(r"^/file/(list|search)$");
        then.json_body(json!({"success": true, "data": {"totalCount":1,"items": [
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

    assert_eq!(cloud.upload(&source, "/").await?, "/upload.bin");
    assert_eq!(cloud.download("/remote.bin", &saved).await?, saved);
    assert_eq!(cloud.list("/").await?.items[0].name, "remote.bin");
    assert_eq!(files.lock().unwrap().len(), 2, "列表不会创建进度对象");

    let options = SyncOptions::default();
    let request = SyncRequest::new(
        SyncEndpoint::Cloud("/".into()),
        SyncEndpoint::Local(sync_dest.clone()),
        options,
    )?;
    let plan = cloud
        .plan_sync_with_options(request, SyncPlanOptions::default().with_path_details(true))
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

#[derive(Debug, PartialEq)]
enum DownloadEvent {
    Created(String),
    Batch(usize, Option<u64>),
    Started,
    Finished(u64),
    Failed,
}

#[derive(Default)]
struct DirectoryProgress {
    events: Vec<DownloadEvent>,
    downloaded: u64,
}

struct DownloadProgress(Arc<Mutex<DirectoryProgress>>);

impl TransferProgress for DownloadProgress {
    fn reset(&self) {}
    fn set_length(&self, _: u64) {}

    fn set_batch(&self, files: usize, bytes: Option<u64>) {
        self.0
            .lock()
            .unwrap()
            .events
            .push(DownloadEvent::Batch(files, bytes));
    }

    fn start(&self) {
        self.0.lock().unwrap().events.push(DownloadEvent::Started);
    }

    fn inc(&self, bytes: u64) {
        self.0.lock().unwrap().downloaded += bytes;
    }

    fn finish(&self) {
        let mut progress = self.0.lock().unwrap();
        let downloaded = progress.downloaded;
        progress.events.push(DownloadEvent::Finished(downloaded));
    }

    fn fail(&self) {
        self.0.lock().unwrap().events.push(DownloadEvent::Failed);
    }
}

fn directory_client(
    server: &MockServer,
    first_body: &'static str,
    second_size: Option<u64>,
) -> anyhow::Result<(Cloud139, Arc<Mutex<DirectoryProgress>>)> {
    for (parent, items) in [
        (
            "/",
            json!([
                {"fileId":"a","name":"a","type":"file","size":4},
                {"fileId":"dir","name":"dir","type":"folder"}
            ]),
        ),
        (
            "dir",
            json!([{"fileId":"b","name":"b","type":"file","size":second_size}]),
        ),
    ] {
        server.mock(|when, then| {
            when.method(POST)
                .path("/file/list")
                .json_body_includes(json!({"parentFileId":parent}).to_string());
            then.json_body(json!({"success":true,"data":{"items":items}}));
        });
    }
    for (id, body) in [("a", first_body), ("b", "567890")] {
        let path = format!("/{id}");
        server.mock(|when, then| {
            when.method(POST)
                .path("/file/getDownloadUrl")
                .json_body(json!({"fileId":id}));
            then.json_body(json!({"success":true,"data":{"url":server.url(&path)}}));
        });
        server.mock(|when, then| {
            when.method(GET).path(&path);
            then.body(body);
        });
    }

    let mut config = Config::default();
    config.personal_cloud_host = Some(server.base_url());
    let progress = Arc::new(Mutex::new(DirectoryProgress::default()));
    let shared = progress.clone();
    let client = Cloud139::new(config)?.with_progress(move |path, _| {
        shared
            .lock()
            .unwrap()
            .events
            .push(DownloadEvent::Created(path.to_owned()));
        Some(Arc::new(DownloadProgress(shared.clone())))
    });
    Ok((client, progress))
}

#[tokio::test]
async fn directory_download_reports_the_whole_batch_before_each_file() -> anyhow::Result<()> {
    use DownloadEvent::*;

    for (size, total) in [(Some(6), Some(10)), (None, None)] {
        let server = MockServer::start();
        let (client, progress) = directory_client(&server, "1234", size)?;
        let dest = tempfile::tempdir()?;
        let options = DownloadOptions::default()
            .with_exact_path(dest.path())
            .with_recursive(true);
        client
            .personal()
            .download_with_options("/", options)
            .await?;
        assert_eq!(
            progress.lock().unwrap().events,
            [
                Created("/a".into()),
                Batch(2, total),
                Started,
                Finished(4),
                Created("/dir/b".into()),
                Batch(2, total),
                Started,
                Finished(10),
            ]
        );
    }
    Ok(())
}

#[tokio::test]
async fn failed_directory_download_skips_progress_for_unstarted_files() -> anyhow::Result<()> {
    use DownloadEvent::*;

    let server = MockServer::start();
    // 首个文件只收到 2 字节，未达到目录列表中的 4 字节。
    let (client, progress) = directory_client(&server, "12", Some(6))?;
    let dest = tempfile::tempdir()?;
    let options = DownloadOptions::default()
        .with_exact_path(dest.path())
        .with_recursive(true);
    assert!(
        client
            .personal()
            .download_with_options("/", options)
            .await
            .is_err()
    );
    assert_eq!(
        progress.lock().unwrap().events,
        [Created("/a".into()), Batch(2, Some(10)), Started, Failed]
    );
    Ok(())
}
