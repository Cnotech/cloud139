//! 将文件写入同目录临时文件，校验完整后再替换目标。
use super::DownloadConflict;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::transfer::DownloadLink;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::{ClientError, invalid};
use crate::execution::{Event, Receipt, Step};
use crate::progress::Progress;
use crate::utils::path::{local_parent_directory, safe_local};
use futures_util::TryStreamExt;
use sha2::{Digest, Sha256};
use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;

pub(in crate::services) struct ScannedDownload<'a> {
    pub file_id: &'a str,
    pub path: &'a Path,
    pub size: Option<u64>,
    pub mtime: Option<i64>,
    pub conflict: DownloadConflict<'a>,
}

pub(in crate::services) async fn download_scanned_personal(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    host: &str,
    file: &ScannedDownload<'_>,
    pb: Option<Progress>,
) -> Result<(), ClientError> {
    let personal = PersonalClient::with_host(config, host, client, ListingRetry::None);
    let link = personal.download_link(file.file_id).await?;
    write_download(
        link,
        file.path,
        pb,
        file.size.and_then(|n| n.try_into().ok()),
        file.conflict,
        file.mtime,
    )
    .await
}

pub(super) async fn download_to_path(
    personal: &PersonalClient<'_>,
    file_id: &str,
    destination: &Path,
    pb: Option<Progress>,
    size: Option<i64>,
    conflict: DownloadConflict<'_>,
) -> Result<(), ClientError> {
    let link = personal.download_link(file_id).await?;
    write_download(link, destination, pb, size, conflict, None).await
}

/// 下载文件到本地
pub(crate) async fn write_download(
    link: DownloadLink<'_>,
    local_path: &Path,
    pb: Option<Progress>,
    listed_size: Option<i64>,
    conflict: DownloadConflict<'_>,
    mtime: Option<i64>,
) -> Result<(), ClientError> {
    let local_error = |error| ClientError::local_io("本地目标文件", local_path, error);
    let destination = local_path.to_owned();
    let existing = tokio::task::spawn_blocking(move || {
        safe_local(&destination)?;
        local_file_metadata(&destination)
    })
    .await
    .map_err(ClientError::background)??;
    if existing.is_some() && matches!(conflict, DownloadConflict::Reject) {
        return Err(local_error(std::io::ErrorKind::AlreadyExists.into()));
    }
    // 重试会复用同一个进度条（clone 共享状态）；每次下载都从头写文件，进度也要归零。
    if let Some(pb) = &pb {
        pb.reset();
        pb.start();
    }

    let mut response = link.open(None, None).await?;

    let parent = local_parent_directory(local_path);
    let managed = link.execution().managed();
    let reject = managed || matches!(conflict, DownloadConflict::Reject);
    let replacement = match conflict {
        DownloadConflict::ReplaceIfUnchanged(version) => Some(version.clone()),
        _ => None,
    };
    if managed {
        if !tokio::fs::symlink_metadata(parent).await?.is_dir() {
            return Err(ClientError::new(crate::ClientErrorDetail::EntryChanged(
                "下载目标的父目录已变化".into(),
            )));
        }
    } else {
        link.execution().create_dirs(parent).await?;
    }

    let expected_size = listed_size
        .and_then(|size| u64::try_from(size).ok())
        .or_else(|| response.content_length());
    if let (Some(pb), Some(total)) = (&pb, expected_size) {
        pb.set_length(total);
    }

    let parent = parent.to_owned();
    let (file, temp_path) = tokio::task::spawn_blocking(move || {
        let staged = tempfile::Builder::new();
        #[cfg(unix)]
        let mut staged = staged;
        if existing.is_none() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                staged.permissions(std::fs::Permissions::from_mode(0o666));
            }
        }
        staged
            .tempfile_in(parent)
            .map(tempfile::NamedTempFile::into_parts)
    })
    .await
    .map_err(ClientError::background)?
    .map_err(local_error)?;
    let mut file = tokio::fs::File::from_std(file);
    let mut digest = (managed || link.sha256.is_some()).then(Sha256::new);
    while let Some(chunk) = response.try_next().await? {
        let chunk = chunk.as_ref();
        link.execution().emit(Event::Check)?;
        if let Some(digest) = &mut digest {
            digest.update(chunk);
        }
        file.write_all(chunk).await.map_err(local_error)?;
        if let Some(pb) = &pb {
            pb.inc(chunk.len() as u64);
        }
    }
    file.flush().await.map_err(local_error)?;
    if let Some(expected) = expected_size {
        let actual = file.metadata().await.map_err(local_error)?.len();
        if actual != expected {
            return Err(ClientError::api(format!(
                "下载大小不匹配：预期 {expected} 字节，实际 {actual} 字节"
            )));
        }
    }
    let sha256 = digest.map(|d| hex::encode(d.finalize()));
    if link.sha256.is_some() && link.sha256 != sha256 {
        return Err(ClientError::api("分享文件摘要与下载内容不符".into()));
    }
    if managed && let Some(sha256) = sha256 {
        file.sync_all().await.map_err(local_error)?;
        link.execution().emit(Event::Intent(Step::Publish {
            path: local_path.to_owned(),
            temporary: temp_path.to_path_buf(),
            sha256,
        }))?;
    }
    let destination = local_path.to_owned();
    let file = tempfile::NamedTempFile::from_parts(file.into_std().await, temp_path);
    tokio::task::spawn_blocking(move || {
        safe_local(&destination)?;
        // 时间戳随临时文件一起发布，避免在回执后按路径误改新文件。
        if let Some(seconds) = mtime {
            file.as_file().set_modified(download_mtime(seconds)?)?;
        }
        if let Some(replacement) = replacement {
            replacement.verify(&destination)?;
            let metadata =
                local_file_metadata(&destination)?.ok_or_else(|| invalid("下载目标已消失"))?;
            file.as_file().set_permissions(metadata.permissions())?;
            file.persist(destination).map_err(|error| error.error)?;
            return Ok(());
        }
        if reject {
            file.persist_noclobber(destination)
                .map_err(|error| error.error)?;
            return Ok(());
        }
        if let Some(metadata) = local_file_metadata(&destination)? {
            file.as_file().set_permissions(metadata.permissions())?;
        }
        file.persist(destination).map_err(|error| error.error)?;
        Ok(())
    })
    .await
    .map_err(ClientError::background)?
    .map_err(|err| match err {
        ClientError {
            detail: crate::ClientErrorDetail::Io(inner),
            ..
        } => local_error(inner),
        _ => err,
    })?;
    link.execution().emit(Event::Receipt(Receipt::Done))
}

fn download_mtime(seconds: i64) -> std::io::Result<SystemTime> {
    let offset = Duration::from_secs(seconds.unsigned_abs());
    if seconds < 0 {
        UNIX_EPOCH.checked_sub(offset)
    } else {
        UNIX_EPOCH.checked_add(offset)
    }
    .ok_or_else(|| std::io::Error::new(ErrorKind::InvalidData, "云端修改时间超出本机范围"))
}

pub(super) fn local_file_metadata(path: &Path) -> Result<Option<std::fs::Metadata>, ClientError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !metadata.permissions().readonly() => {
            Ok(Some(metadata))
        }
        Ok(_) => Err(invalid(format!(
            "本地目标不是可写的普通文件: {}",
            crate::display_native_path(path)
        ))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(ClientError::local_io("本地目标文件", path, error)),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn download_mtime_preserves_signed_unix_seconds() {
        let second = Duration::from_secs(1);
        assert_eq!(download_mtime(-1).unwrap(), UNIX_EPOCH - second);
        assert_eq!(download_mtime(0).unwrap(), UNIX_EPOCH);
        assert_eq!(download_mtime(1).unwrap(), UNIX_EPOCH + second);
    }

    #[tokio::test]
    async fn managed_download_cannot_replace_or_publish_without_permission() {
        let (url, _) = spawn_server(false, b"new content");
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("target");
        std::fs::write(&target, b"original").unwrap();
        let client = crate::Cloud139::new(Config::default()).unwrap();
        let managed = client.clone().with_managed_execution(|_| Ok(()));
        assert!(!client.http.execution.managed());
        let untouched = write_download(
            DownloadLink::from_url_for_test(&managed.http, &url),
            &target,
            None,
            None,
            DownloadConflict::default(),
            None,
        )
        .await;
        assert!(untouched.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        let fresh = directory.path().join("fresh");
        let managed = client.with_managed_execution(|event| match event {
            Event::Intent(_) => Err(invalid("拒绝写入")),
            _ => Ok(()),
        });
        let denied = write_download(
            DownloadLink::from_url_for_test(&managed.http, &url),
            &fresh,
            None,
            None,
            DownloadConflict::default(),
            None,
        )
        .await;
        assert!(denied.is_err());
        assert!(!fresh.exists());
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    #[derive(Default)]
    struct ProgressCounter(std::sync::atomic::AtomicU64);

    impl ProgressCounter {
        fn position(&self) -> u64 {
            self.0.load(Ordering::Relaxed)
        }
    }

    impl crate::progress::TransferProgress for ProgressCounter {
        fn reset(&self) {
            self.0.store(0, Ordering::Relaxed);
        }

        fn set_length(&self, _: u64) {}

        fn inc(&self, bytes: u64) {
            self.0.fetch_add(bytes, Ordering::Relaxed);
        }

        fn finish(&self) {}

        fn fail(&self) {}
    }

    async fn test_download_file(
        url: &str,
        path: &Path,
        pb: Option<Progress>,
        size: Option<i64>,
    ) -> Result<(), ClientError> {
        let client = HttpClientWrapper::new().unwrap();
        write_download(
            DownloadLink::from_url_for_test(&client, url),
            path,
            pb,
            size,
            DownloadConflict::Overwrite,
            None,
        )
        .await
    }

    /// 第一个连接只发一半的 body（触发不完整响应），其余连接完整发送。
    fn spawn_server(partial_first: bool, body: &'static [u8]) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let n = counter.fetch_add(1, Ordering::SeqCst);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                if partial_first && n == 0 {
                    let _ = stream.write_all(&body[..body.len() / 2]);
                } else {
                    let _ = stream.write_all(body);
                }
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}"), hits)
    }

    /// 同一个进度条复用（重试）时，进度必须从 0 重新累加，不能叠加。
    #[tokio::test]
    async fn download_restarts_progress_on_retry() {
        let (url, _hits) = spawn_server(false, b"0123456789");
        let dir = tempfile::tempdir().expect("tmp");
        let pb = Arc::new(ProgressCounter::default());

        test_download_file(&url, &dir.path().join("a"), Some(pb.clone()), None)
            .await
            .expect("first download");
        assert_eq!(pb.position(), 10);

        test_download_file(&url, &dir.path().join("b"), Some(pb.clone()), None)
            .await
            .expect("second download");
        assert_eq!(pb.position(), 10, "第二次应从头累加，不是 20");
    }

    /// 中途断流后重试：进度先归零，最终不超过文件大小。
    #[tokio::test]
    async fn partial_body_then_retry_keeps_position_within_file_size() {
        let (url, hits) = spawn_server(true, b"0123456789");
        let dir = tempfile::tempdir().expect("tmp");
        let pb = Arc::new(ProgressCounter::default());

        let target = dir.path().join("a");
        std::fs::write(&target, b"existing").unwrap();
        let first = test_download_file(&url, &target, Some(pb.clone()), None).await;
        assert!(first.is_err(), "半包应当报错");
        assert_eq!(std::fs::read(&target).unwrap(), b"existing");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        let after_first = pb.position();

        test_download_file(&url, &target, Some(pb.clone()), None)
            .await
            .expect("retry download");
        assert_eq!(std::fs::read(&target).unwrap(), b"0123456789");
        assert_eq!(
            pb.position(),
            10,
            "重试前归零，结束后等于文件大小（首次已下载 {after_first}）"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    /// 在下载成功将进度补齐到文件大小之前检查进度。
    #[tokio::test]
    async fn failed_download_resets_stale_progress_before_completion() {
        let (url, _) = spawn_server(true, b"0123456789");
        let dir = tempfile::tempdir().expect("tmp");
        let pb = Arc::new(ProgressCounter::default());
        pb.0.store(7, Ordering::Relaxed);

        let result =
            test_download_file(&url, &dir.path().join("out"), Some(pb.clone()), None).await;
        assert!(result.is_err(), "incomplete body must fail");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(
            pb.position() <= 5,
            "stale progress must be cleared before streaming: {}",
            pb.position()
        );
    }

    #[tokio::test]
    async fn http_error_does_not_create_or_truncate_destination() {
        use httpmock::prelude::*;
        let server = MockServer::start();
        let error_page = server.mock(|when, then| {
            when.method(GET).path("/download");
            then.status(503).body("upstream unavailable");
        });
        let dir = tempfile::tempdir().expect("tmp");
        let existing = dir.path().join("existing");
        std::fs::write(&existing, b"keep original").expect("write original");
        let missing = dir.path().join("missing");

        for path in [&existing, &missing] {
            let err = test_download_file(&server.url("/download"), path, None, None)
                .await
                .expect_err("HTTP error must not be treated as a file");
            match err {
                err @ ClientError {
                    detail: crate::ClientErrorDetail::Http(_),
                    ..
                } => {
                    assert_eq!(err.http_status(), Some(503))
                }
                other => panic!("unexpected error: {other}"),
            }
        }
        assert_eq!(
            std::fs::read(&existing).expect("original remains"),
            b"keep original"
        );
        assert!(!missing.exists(), "HTTP error must not create destination");
        error_page.assert_calls(2);
    }
}
