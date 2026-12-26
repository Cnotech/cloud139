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
    let options = DownloadOptions::to_path(&path);
    let id = EntryRef::Id("file");
    let conditional = options.with_conflict(DownloadConflict::ReplaceIfUnchanged(&version));
    assert!(
        drive
            .download_with_options(id, conditional.with_recursive())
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
