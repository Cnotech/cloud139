//! 下载个人云文件和目录到本地。

use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::transfer::DownloadLink;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::{ClientError, invalid};
use crate::models::stream::{OpenFileOptions, OpenedFile};
use crate::progress::{Progress, ProgressFactory, complete_progress};
use crate::utils::path::{check_destination_collisions, local_parent_directory, safe_local};
use crate::utils::remote_path;
use futures_util::TryStreamExt;
use sha2::{Digest, Sha256};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

async fn resolve_file_link<'a>(
    personal: &'a PersonalClient<'_>,
    remote: &str,
) -> Result<(DownloadLink<'a>, Option<u64>), ClientError> {
    let (entry, size) = super::directory::resolve_entry(personal, remote).await?;
    if entry.folder {
        return Err(invalid("目标路径不是文件"));
    }
    let link = personal.download_link(&entry.id).await?;
    Ok((link, size.and_then(|n| n.try_into().ok())))
}

pub(crate) async fn download_url(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    remote: &str,
) -> Result<String, ClientError> {
    let personal = PersonalClient::connect(config, http, ListingRetry::None).await?;
    let (link, _) = resolve_file_link(&personal, remote).await?;
    Ok(link.into_url())
}

pub(crate) async fn open_file(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    remote: &str,
    options: OpenFileOptions,
) -> Result<OpenedFile, ClientError> {
    let personal = PersonalClient::connect(config, http, ListingRetry::None).await?;
    let (link, size) = resolve_file_link(&personal, remote).await?;
    link.open(options.range, size).await
}

pub(crate) async fn open_file_by_id(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    id: &crate::FileId,
    options: OpenFileOptions,
) -> Result<OpenedFile, ClientError> {
    let personal = PersonalClient::connect(config, http, ListingRetry::None).await?;
    personal
        .download_link(&id.0)
        .await?
        .open(options.range, None)
        .await
}

async fn download_personal(
    personal: &PersonalClient<'_>,
    remote_path: &str,
    file_id: &str,
    local_path: &Path,
    pb: Option<Progress>,
    listed_size: Option<i64>,
) -> Result<PathBuf, ClientError> {
    let mut link = personal.download_link(file_id).await?;

    if tokio::fs::metadata(local_path)
        .await
        .is_ok_and(|meta| meta.is_dir())
    {
        let file_name = link.name.take().unwrap_or_else(|| {
            remote_path
                .trim_start_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(remote_path)
                .to_string()
        });
        remote_path::validate_name(&file_name)?;
        let file_path = local_path.join(&file_name);
        write_download(link, &file_path, pb, listed_size).await?;
        return Ok(file_path);
    } else {
        write_download(link, local_path, pb, listed_size).await?;
    }

    Ok(local_path.to_owned())
}

pub(super) async fn download_scanned_personal(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    host: &str,
    file_id: &str,
    local_path: &Path,
    pb: Option<Progress>,
    size: Option<u64>,
) -> Result<(), ClientError> {
    let personal = PersonalClient::with_host(config, host, client, ListingRetry::None);
    download_to_path(
        &personal,
        file_id,
        local_path,
        pb,
        size.and_then(|size| i64::try_from(size).ok()),
    )
    .await
}

async fn download_to_path(
    personal: &PersonalClient<'_>,
    file_id: &str,
    destination: &Path,
    pb: Option<Progress>,
    size: Option<i64>,
) -> Result<(), ClientError> {
    let link = personal.download_link(file_id).await?;
    write_download(link, destination, pb, size).await
}

pub(super) async fn personal_content_sha256(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    host: &str,
    file_id: &str,
    expected_size: Option<u64>,
) -> Result<String, ClientError> {
    let personal = PersonalClient::with_host(config, host, client, ListingRetry::None);
    let mut body = personal
        .download_link(file_id)
        .await?
        .open(None, None)
        .await?;
    let mut hasher = Sha256::new();
    let mut bytes = 0;
    while let Some(chunk) = body.try_next().await? {
        let chunk = chunk.as_ref();
        bytes += chunk.len() as u64;
        if expected_size.is_some_and(|size| bytes > size) {
            return Err(ClientError::Api(
                "读取校验内容时，远端文件大于预期大小".into(),
            ));
        }
        hasher.update(chunk);
    }
    if expected_size.is_some_and(|size| bytes != size) {
        return Err(ClientError::Api(
            "读取校验内容时，远端文件大小与列表不一致".into(),
        ));
    }
    Ok(hex::encode(hasher.finalize()))
}

/// 下载文件到本地
async fn write_download(
    link: DownloadLink<'_>,
    local_path: &Path,
    pb: Option<Progress>,
    listed_size: Option<i64>,
) -> Result<(), ClientError> {
    let local_error = |error| ClientError::local_io("本地目标文件", local_path, error);
    let destination = local_path.to_owned();
    let existing = tokio::task::spawn_blocking(move || {
        safe_local(&destination)?;
        local_file_metadata(&destination)
    })
    .await
    .map_err(ClientError::background)??;
    // 重试会复用同一个进度条（clone 共享状态）；每次下载都从头写文件，进度也要归零。
    if let Some(pb) = &pb {
        pb.reset();
        pb.start();
    }

    let mut response = link.open(None, None).await?;

    let parent = local_parent_directory(local_path);
    create_local_directory(parent).await?;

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
    while let Some(chunk) = response.try_next().await? {
        let chunk = chunk.as_ref();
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
    let destination = local_path.to_owned();
    let file = tempfile::NamedTempFile::from_parts(file.into_std().await, temp_path);
    tokio::task::spawn_blocking(move || {
        safe_local(&destination)?;
        if let Some(metadata) = local_file_metadata(&destination)? {
            file.as_file().set_permissions(metadata.permissions())?;
        }
        file.persist(destination).map_err(|error| error.error)?;
        Ok(())
    })
    .await
    .map_err(ClientError::background)?
    .map_err(|err| match err {
        ClientError::Io(inner) => local_error(inner),
        _ => err,
    })
}

async fn create_local_directory(path: &Path) -> Result<(), ClientError> {
    tokio::fs::create_dir_all(path)
        .await
        .map_err(|err| ClientError::local_io("本地目标目录", path, err))
}

fn local_file_metadata(path: &Path) -> Result<Option<std::fs::Metadata>, ClientError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !metadata.permissions().readonly() => {
            Ok(Some(metadata))
        }
        Ok(_) => Err(invalid(format!(
            "本地目标不是可写的普通文件: {}",
            path.display()
        ))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(ClientError::local_io("本地目标文件", path, error)),
    }
}

/// 下载的保存位置和目录处理方式。
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct DownloadOptions<'a> {
    /// 本地保存位置，省略时根据云端路径推导文件名。已有目录和以 `/` 结尾的路径默认会拼接云端名称。
    pub local_path: Option<&'a Path>,
    /// 允许递归下载目录。
    pub recursive: bool,
    /// 将本地路径直接用作目标，适用于将目录内容下载到已有目录。
    pub exact_destination: bool,
}

impl<'a> DownloadOptions<'a> {
    /// 下载到指定路径。递归下载时直接将内容写入该目录。
    pub fn to_path(local_path: &'a Path) -> Self {
        Self {
            local_path: Some(local_path),
            exact_destination: true,
            ..Self::default()
        }
    }

    /// 允许递归下载目录。
    #[must_use]
    pub fn with_recursive(mut self) -> Self {
        self.recursive = true;
        self
    }

    /// 推导下载目标，便于在下载前检查本地路径。
    pub fn destination(&self, remote: &str) -> Result<PathBuf, ClientError> {
        let remote = remote_path::normalize(remote)?;
        Ok(self.destination_for_normalized_path(&remote))
    }

    fn destination_for_normalized_path(&self, remote: &str) -> PathBuf {
        let name = remote
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("download");
        match self.local_path.filter(|path| !path.as_os_str().is_empty()) {
            Some(path)
                if !self.exact_destination
                    && (path.is_dir() || path.as_os_str().as_encoded_bytes().ends_with(b"/")) =>
            {
                path.join(name)
            }
            Some(path) => path.to_owned(),
            None => PathBuf::from(name),
        }
    }
}

pub(crate) async fn download_path(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    remote: &str,
    options: DownloadOptions<'_>,
    progress: Option<&ProgressFactory<'_>>,
) -> Result<PathBuf, ClientError> {
    let remote = remote_path::normalize(remote)?;
    let destination = options.local_path.map(Path::to_owned);
    let (local, remote) = tokio::task::spawn_blocking(move || {
        let options = DownloadOptions {
            local_path: destination.as_deref(),
            recursive: options.recursive,
            exact_destination: options.exact_destination,
        };
        let local = options.destination_for_normalized_path(&remote);
        (local, remote)
    })
    .await
    .map_err(ClientError::background)?;
    crate::debug!("准备下载文件 remote={} local={}", remote, local.display());
    download_normalized(
        config,
        client,
        remote,
        &local,
        options.recursive,
        options.exact_destination,
        DownloadProgress::PerFile(progress),
    )
    .await
}

pub(super) async fn download_remote_path(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    remote: &str,
    local: &Path,
    pb: Option<Progress>,
    recursive: bool,
) -> Result<(), ClientError> {
    let remote = remote_path::normalize(remote)?;
    download_normalized(
        config,
        client,
        remote,
        local,
        recursive,
        false,
        DownloadProgress::CallerManaged(pb),
    )
    .await
    .map(|_| ())
}

enum DownloadProgress<'a> {
    CallerManaged(Option<Progress>),
    PerFile(Option<&'a ProgressFactory<'a>>),
}

async fn download_normalized(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    remote: String,
    local: &Path,
    recursive: bool,
    exact_destination: bool,
    progress: DownloadProgress<'_>,
) -> Result<PathBuf, ClientError> {
    use super::directory as dirs;
    crate::utils::path::check_local_path(local).await?;
    if remote == "/" && !recursive {
        return Err(ClientError::UnsupportedDownloadDirectory);
    }
    let personal = PersonalClient::connect(config, client, ListingRetry::None).await?;
    let (entry, size) = dirs::resolve_entry(&personal, &remote).await?;
    if !entry.folder {
        let (pb, owns_progress) = match progress {
            DownloadProgress::CallerManaged(pb) => (pb, false),
            DownloadProgress::PerFile(make) => (
                make.and_then(|make| make(&remote, progress_size(size))),
                true,
            ),
        };
        let result = if exact_destination {
            download_to_path(&personal, &entry.id, local, pb.clone(), size)
                .await
                .map(|_| local.to_owned())
        } else {
            download_personal(&personal, &remote, &entry.id, local, pb.clone(), size).await
        };
        if owns_progress {
            complete_progress(pb.as_ref(), result.is_ok());
        }
        return result;
    }
    if !recursive {
        return Err(ClientError::UnsupportedDownloadDirectory);
    }
    if tokio::fs::metadata(local)
        .await
        .is_ok_and(|meta| meta.is_file())
    {
        return Err(invalid(format!(
            "本地目标 {} 已存在且为文件",
            local.display()
        )));
    }
    let entries = dirs::tree_with_listing(&personal, remote.clone(), entry.id).await?;
    let root = local.to_owned();
    let plan =
        tokio::task::spawn_blocking(move || plan_directory_download(entries, &remote, &root))
            .await
            .map_err(ClientError::background)??;
    create_local_directory(local).await?;
    let mut files = plan.iter().filter(|(entry, _, _)| !entry.folder);
    let count = files.clone().count();
    let total = files.try_fold(0u64, |sum, (entry, _, _)| {
        sum.checked_add(u64::try_from(entry.size?).ok()?)
    });
    let pbs = plan_progress(&plan, progress);
    for ((entry, id, relative), pb) in plan.into_iter().zip(pbs) {
        let dest = local.join(relative);
        crate::utils::path::check_local_path(&dest).await?;
        if entry.folder {
            create_local_directory(&dest).await?;
        } else {
            if let Some(pb) = &pb {
                pb.set_batch(count, total);
            }
            let result = download_to_path(&personal, &id, &dest, pb.clone(), entry.size).await;
            complete_progress(pb.as_ref(), result.is_ok());
            result.map_err(|error| {
                error.context(format!("下载 {} 失败；此前条目可能已完成", entry.path))
            })?;
        }
    }
    Ok(local.to_owned())
}

/// 为计划里的每个文件创建进度对象（目录项为 `None`），与计划逐项对齐。
///
/// 必须在下载第一个文件之前整体创建：逐个创建时任务总量只在该文件开始时才长一截，
/// 每下完一个文件「已传」都恰好追平「总量」，进度条会反复跳到 100% 再回落；
/// 整体创建后总量一开始就是整个目录的大小，进度单调递增。
fn plan_progress(
    plan: &[(super::directory::TreeEntry, String, PathBuf)],
    progress: DownloadProgress<'_>,
) -> Vec<Option<Progress>> {
    let make = match progress {
        DownloadProgress::PerFile(make) => make,
        DownloadProgress::CallerManaged(_) => None,
    };
    plan.iter()
        .map(|(entry, _, _)| {
            if entry.folder {
                return None;
            }
            make.and_then(|make| make(&entry.path, progress_size(entry.size)))
        })
        .collect()
}

fn plan_directory_download(
    entries: Vec<(super::directory::TreeEntry, String)>,
    remote: &str,
    root: &Path,
) -> Result<Vec<(super::directory::TreeEntry, String, PathBuf)>, ClientError> {
    let mut plan = Vec::with_capacity(entries.len());
    // 写入文件前检查所有目标路径。
    for (entry, id) in entries {
        let rel = entry
            .path
            .strip_prefix(remote.trim_end_matches('/'))
            .ok_or(ClientError::InvalidFilePath)?
            .trim_start_matches('/');
        let relative = PathBuf::from(rel);
        let dest = root.join(&relative);
        safe_local(&dest)?;
        if dest.exists() {
            if dest.is_dir() != entry.folder {
                let kind = if entry.folder { "文件" } else { "目录" };
                return Err(invalid(format!(
                    "本地路径 {} 已存在同名{kind}",
                    dest.display()
                )));
            }
            if !entry.folder {
                local_file_metadata(&dest)?;
            }
        }
        plan.push((entry, id, relative));
    }
    let paths = plan
        .iter()
        .map(|(entry, _, relative)| (relative.as_path(), entry.folder));
    check_destination_collisions(root, paths).map_err(ClientError::from_anyhow)?;
    Ok(plan)
}

fn progress_size(size: Option<i64>) -> u64 {
    size.and_then(|size| u64::try_from(size).ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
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
                err @ ClientError::Http(_) => {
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

    /// 目录下载的进度对象必须按整份计划一次性创建：逐个创建时每下完一个文件，
    /// 「已传」都会恰好追平「总量」，进度条反复跳到 100% 再回落。
    #[test]
    fn directory_progress_is_created_for_the_whole_plan_up_front() {
        let entry =
            |path: &str, folder: bool, size: Option<i64>| super::super::directory::TreeEntry {
                path: path.to_string(),
                folder,
                size,
                modified: None,
            };
        let plan = vec![
            (
                entry("/d/a", true, None),
                "1".to_string(),
                PathBuf::from("a"),
            ),
            (
                entry("/d/a/x.txt", false, Some(10)),
                "2".to_string(),
                PathBuf::from("a/x.txt"),
            ),
            (
                entry("/d/y.txt", false, Some(5)),
                "3".to_string(),
                PathBuf::from("y.txt"),
            ),
        ];
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = Arc::clone(&calls);
        let make = move |path: &str, size: u64| -> Option<Progress> {
            log.lock().unwrap().push((path.to_string(), size));
            Some(Arc::new(ProgressCounter::default()))
        };
        let pbs: Vec<bool> = plan_progress(&plan, DownloadProgress::PerFile(Some(&make)))
            .iter()
            .map(Option::is_some)
            .collect();
        assert_eq!(
            pbs,
            vec![false, true, true],
            "目录项没有进度对象，文件各一个"
        );
        // 两次工厂调用都在任何下载之前发生，大小取自目录列表。
        assert_eq!(
            *calls.lock().unwrap(),
            vec![("/d/a/x.txt".to_string(), 10), ("/d/y.txt".to_string(), 5)]
        );
        // 没有工厂 / 调用方自管进度：整体为 None。
        assert!(
            plan_progress(&plan, DownloadProgress::PerFile(None))
                .iter()
                .all(Option::is_none)
        );
        assert!(
            plan_progress(&plan, DownloadProgress::CallerManaged(None))
                .iter()
                .all(Option::is_none)
        );
    }
}
#[cfg(test)]
#[path = "../tests/download_hash_test.rs"]
mod download_hash_test;
