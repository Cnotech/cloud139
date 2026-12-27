use cloud139::{
    Cloud139, Config, EntryRef,
    download::{DownloadConflict, DownloadOptions, FileVersion},
    upload::{RemoteFileVersion, UploadConflict, UploadOptions},
};
use httpmock::prelude::*;
use serde_json::json;

#[tokio::test]
async fn conditional_replacement_requires_a_complete_current_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    std::fs::write(&path, b"old").unwrap();
    let version = FileVersion::read(&path).await.unwrap();
    let digest = hex::encode(version.sha256());
    assert_eq!(
        FileVersion::from_parts(version.identity().as_str(), &digest).unwrap(),
        version
    );
    assert!(FileVersion::from_parts("id", "").is_err());
    assert!(RemoteFileVersion::new("/", &digest).is_err());
    assert!(RemoteFileVersion::new("file", "bad").is_err());
    let server = MockServer::start();
    let mut config = Config::default();
    config.personal_cloud_host = Some(server.base_url());
    let client = Cloud139::new(config).unwrap();
    let drive = client.personal();
    let link = server.mock(|when, then| {
        when.path("/file/getDownloadUrl");
        then.json_body(
            json!({"success":true,"data":{"url":server.url("/data"),"fileName":"file"}}),
        );
    });
    server.mock(|when, then| {
        when.path("/data");
        then.body("new");
    });
    let options = DownloadOptions::default().with_exact_path(&path);
    let id = EntryRef::Id("file");
    let conditional = options.with_conflict(DownloadConflict::ReplaceIfUnchanged(&version));
    assert!(
        drive
            .download_with_options(id, conditional.with_recursive(true))
            .await
            .is_err()
    );
    let upload = UploadOptions::default().with_conflict(UploadConflict::ReplaceIfUnchanged(
        RemoteFileVersion::new("file", &digest).unwrap(),
    ));
    assert!(
        drive
            .upload_with_options(dir.path(), "/file", upload)
            .await
            .is_err()
    );
    link.assert_calls(0);
    assert!(
        drive
            .download_with_options(id, options.with_conflict(DownloadConflict::Reject))
            .await
            .is_err()
    );
    drive.download_with_options(id, conditional).await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    std::fs::write(&path, b"edited").unwrap();
    assert!(drive.download_with_options(id, conditional).await.is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"edited");
}

#[tokio::test]
async fn cached_version_detects_same_size_edits_and_replacements_with_restored_mtime() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input");
    std::fs::write(&path, b"abc").unwrap();
    let old_time = path.metadata().unwrap().modified().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
    let cache = cloud139::FileVersionCache::default();
    let first = cache.read(&path).await.unwrap();
    assert_eq!(first, cache.clone().read(&path).await.unwrap());
    for (replace, body) in [(false, b"xyz"), (true, b"123")] {
        if replace {
            std::fs::rename(&path, dir.path().join("before")).unwrap();
        }
        std::fs::write(&path, body).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old_time)
            .unwrap();
        let current = cache.read(&path).await.unwrap();
        assert_ne!(current.sha256(), first.sha256());
        assert_eq!(current, FileVersion::read(&path).await.unwrap());
    }
}

#[tokio::test]
async fn file_and_directory_uploads_submit_current_hash_with_shared_cache() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    let mut config = Config::default();
    config.personal_cloud_host = Some(server.base_url());
    let client = Cloud139::new(config).unwrap();
    let drive = client.personal();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("input.bin");
    let cache = cloud139::FileVersionCache::default();
    for (source, body) in [(file.as_path(), b"abc"), (dir.path(), b"xyz")] {
        std::fs::write(&file, body).unwrap();
        let digest = hex::encode(FileVersion::read(&file).await.unwrap().sha256());
        let create = server.mock(|when, then| {
            when.method(POST).path("/file/create").json_body_includes(
                json!({"name":"input.bin","contentHash":digest,"size":3}).to_string(),
            );
            then.json_body(json!({"success":true,"data":{
                "fileId":"new","fileName":"input.bin","rapidUpload":true
            }}));
        });
        let mut options = UploadOptions::default().with_version_cache(cache.clone());
        options.contents_only = source == dir.path();
        drive
            .upload_with_options(source, "/", options)
            .await
            .unwrap();
        create.assert_calls(1);
    }
}
