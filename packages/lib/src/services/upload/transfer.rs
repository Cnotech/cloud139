use super::checked_upload_size;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::transfer::put_upload_part;
use crate::client::api::upload::UploadFile;
use crate::client::http::HttpClientWrapper;
use crate::error::ClientError;
use crate::models::upload::{PersonalPartInfo, UploadLayout};
use crate::progress::Progress;
use crate::protocol;
use crate::utils::retry::with_client_retries;
use std::collections::HashMap;
use std::path::Path;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, SeekFrom};

/// 上传写步骤的重试：与读请求同口径（最多 4 次重试，退避 2/4/8/16 秒）。
///
/// 只挂在能安全重放的两步上：取分片地址与分片 PUT；完成上传的结果不确定时另有只读复核。
/// 创建上传不重试（每次都会新建文件条目），改名+回收不重试（多步状态迁移）。
const UPLOAD_RETRIES: u32 = 4;
const UPLOAD_BACKOFF_SECS: u64 = 2;
/// 分片 PUT 只重试 1 次：一次分片传输停滞要等满一个 90 秒空闲窗口，
/// 路径真的断了时多重试会把单对象的等待成倍放大；下一轮同步仍是兜底。
const UPLOAD_PART_RETRIES: u32 = 1;

#[derive(Debug)]
pub(in crate::services) struct UploadReceipt {
    pub(in crate::services) name: Option<String>,
    pub(in crate::services) id: String,
    pub(in crate::services) size: u64,
    pub(in crate::services) sha256: String,
}

pub(in crate::services) async fn transfer_to_parent(
    personal: &PersonalClient<'_>,
    local_path: &Path,
    parent_file_id: &str,
    file_name: &str,
    file_size: i64,
    pb: Option<Progress>,
) -> Result<UploadReceipt, ClientError> {
    if file_size < 0 {
        return Err(ClientError::InvalidFilePath);
    }
    let file_size = checked_upload_size(local_path)?;
    if let Some(pb) = &pb {
        pb.set_length(file_size as u64);
    }
    let layout = UploadLayout::new(file_size, personal.upload_part_size(file_size))?;
    crate::debug!("开始计算文件 SHA-256");
    let path = local_path.to_owned();
    let content_hash =
        tokio::task::spawn_blocking(move || crate::utils::crypto::calc_file_sha256(path))
            .await
            .map_err(|error| ClientError::from(error).context("计算文件哈希失败"))??;
    let response = personal
        .create_upload(UploadFile {
            local_path,
            file_name,
            layout,
            parent_file_id,
            content_hash: &content_hash,
        })
        .await?;
    let receipt = UploadReceipt {
        name: response.name,
        id: response.file_id,
        size: file_size as u64,
        sha256: content_hash,
    };
    if let Some(pending) = response.pending {
        crate::debug!("开始上传分片");
        if let Some(pb) = &pb {
            pb.start();
        }
        upload_parts(UploadPartsParams {
            personal,
            local_path,
            parent_file_id,
            upload_id: &pending.upload_id,
            file_id: &receipt.id,
            layout,
            content_hash: &receipt.sha256,
            initial_parts: &pending.parts,
            pb,
        })
        .await?;
    } else {
        crate::debug!("服务端确认秒传或创建空文件");
    }
    Ok(receipt)
}

struct UploadPartsParams<'a> {
    personal: &'a PersonalClient<'a>,
    local_path: &'a Path,
    /// 父目录 ID：完成上传结果不确定时，用于只读复核文件是否已提交。
    parent_file_id: &'a str,
    upload_id: &'a str,
    file_id: &'a str,
    layout: UploadLayout,
    content_hash: &'a str,
    initial_parts: &'a [PersonalPartInfo],
    pb: Option<Progress>,
}

async fn upload_parts(params: UploadPartsParams<'_>) -> Result<(), ClientError> {
    let personal = params.personal;
    let local_path = params.local_path;
    let parent_file_id = params.parent_file_id;
    let upload_id = params.upload_id;
    let file_id = params.file_id;
    let layout = params.layout;
    let file_size = layout.file_size();
    let content_hash = params.content_hash;
    let file = tokio::fs::File::open(local_path).await?;
    if file.metadata().await?.len() < file_size as u64 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "本地文件在上传前被截断",
        )
        .into());
    }
    let part_count = layout.part_count();

    for batch_start in (0..part_count).step_by(protocol::UPLOAD_PARTS_PER_REQUEST as usize) {
        let batch_end = (batch_start + protocol::UPLOAD_PARTS_PER_REQUEST).min(part_count);
        let upload_urls = if batch_start == 0 {
            params
                .initial_parts
                .iter()
                .map(|part| (part.part_number, part.upload_url.clone()))
                .collect()
        } else {
            // 签名地址会过期：每次重试都重新取这一批的地址。
            with_client_retries(UPLOAD_RETRIES, UPLOAD_BACKOFF_SECS, || async {
                personal
                    .upload_urls(file_id, upload_id, batch_start..batch_end, layout)
                    .await
            })
            .await?
        };
        for i in batch_start..batch_end {
            let (offset, read_size) = layout.part_offset_and_size(i);
            let part_number = (i + 1) as i32;
            crate::debug!("正在上传分片 part={}/{}", part_number, part_count);
            // 同一个 uploadId + 分片号重传即覆盖同一片；每次尝试重新定位到分片起点，
            // 进度回到该分片起始字节，避免失败重试把字节数重复累加。
            let file = &file;
            let upload_urls = &upload_urls;
            with_client_retries(UPLOAD_PART_RETRIES, UPLOAD_BACKOFF_SECS, || {
                let pb = params.pb.clone();
                async move {
                    if let Some(pb) = &pb {
                        pb.set_position(offset as u64);
                    }
                    let mut part = file.try_clone().await?;
                    part.seek(SeekFrom::Start(offset as u64)).await?;
                    upload_part(
                        personal.http_client,
                        upload_urls,
                        part_number,
                        part,
                        read_size as u64,
                        pb.clone(),
                    )
                    .await
                }
            })
            .await?;
            if let Some(pb) = &params.pb {
                pb.confirm(read_size as u64);
            }
        }
    }

    // 完成上传用同一 fileId + uploadId + 内容哈希提交。重放本身是幂等的，
    // 但服务端没有把这个语义写进契约：重试用尽后先只读复核文件是否已提交，
    // 确认已提交就按成功继续，确认不了才按失败报告（下一轮同步重传）。
    let completed = with_client_retries(UPLOAD_RETRIES, UPLOAD_BACKOFF_SECS, || async {
        personal
            .complete_upload(file_id, upload_id, content_hash)
            .await
    })
    .await;
    match completed {
        Ok(()) => Ok(()),
        Err(error) => {
            // 业务码明确拒绝说明服务端没有提交，不需要复核；其它失败（网络、超时、
            // 重放后的会话不存在等）结果不确定，先只读复核再决定。
            let confirmed = !matches!(error, ClientError::Api(_))
                && confirm_completed_upload(
                    personal,
                    parent_file_id,
                    file_id,
                    file_size,
                    content_hash,
                )
                .await;
            if confirmed {
                crate::warn!("完成上传结果不确定，只读复核确认已提交 file_id={file_id}");
                Ok(())
            } else {
                Err(error)
            }
        }
    }
}

/// 完成上传结果不确定时，按同一 fileId 只读复核父目录：
/// 文件 ID、类型、大小和内容哈希都一致才算已提交。
///
/// 完成前云端不会列出该条目，完成后才带大小和内容哈希，所以四项都对上足以证明提交成功。
/// 复核本身失败（网络、列表错误）或服务端没给可比哈希时，一律不确认。
async fn confirm_completed_upload(
    personal: &PersonalClient<'_>,
    parent_file_id: &str,
    file_id: &str,
    file_size: i64,
    content_hash: &str,
) -> bool {
    let listing = personal.with_listing_retry(ListingRetry::DIRECTORY);
    let Ok(items) = listing.list_files(parent_file_id).await else {
        return false;
    };
    items.iter().any(|item| {
        item.file_id.as_deref() == Some(file_id)
            && !item.is_folder()
            && item.size == Some(file_size)
            && item
                .content_sha256()
                .is_some_and(|hash| hash.eq_ignore_ascii_case(content_hash))
    })
}

async fn upload_part(
    client: &HttpClientWrapper,
    upload_urls: &HashMap<i32, String>,
    part_number: i32,
    reader: impl AsyncRead + Send + Unpin + 'static,
    size: u64,
    pb: Option<Progress>,
) -> Result<(), ClientError> {
    let upload_url = upload_urls
        .get(&part_number)
        .ok_or_else(|| ClientError::Api(format!("找不到分片 {part_number} 的上传 URL")))?;
    let stream = futures_util::stream::try_unfold(
        (reader, size, pb),
        |(mut reader, remaining, pb)| async move {
            if remaining == 0 {
                return Ok::<_, std::io::Error>(None);
            }
            let mut chunk = vec![0; remaining.min(64 * 1024) as usize];
            reader.read_exact(&mut chunk).await?;
            let read = chunk.len() as u64;
            if let Some(pb) = &pb {
                pb.inc(read);
            }
            Ok(Some((chunk, (reader, remaining - read, pb))))
        },
    );
    put_upload_part(client, upload_url, part_number, size, stream).await
}

#[cfg(test)]
mod tests {
    use super::{UploadPartsParams, upload_parts};
    use crate::client::api::personal::client::{ListingRetry, PersonalClient};
    use crate::client::http::HttpClientWrapper;
    use crate::config::personal::PersonalConfig;
    use crate::error::ClientError;
    use crate::models::upload::UploadLayout;
    use httpmock::prelude::*;
    use serde_json::json;

    #[tokio::test]
    async fn upload_reuses_initial_urls_and_fetches_only_the_remaining_batch() {
        let server = MockServer::start();
        let config = crate::config::Config::default();
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), vec![b'x'; 101]).unwrap();
        let part = server.mock(|when, then| {
            when.method(PUT)
                .path("/initial")
                .body("x")
                .header("Content-Type", "application/octet-stream")
                .header("Content-Length", "1")
                .header("Origin", "https://yun.139.com")
                .header("Referer", "https://yun.139.com/");
            then.status(200);
        });
        let tail = server.mock(|when, then| {
            when.method(PUT).path("/tail").body("x");
            then.status(200);
        });
        let first_reissue = server.mock(|when, then| {
            when.method(POST)
                .path("/file/getUploadUrl")
                .json_body_includes(r#"{"partInfos":[{"partNumber":1}]}"#);
            then.status(500);
        });
        let urls = server.mock(|when, then| {
            when.method(POST).path("/file/getUploadUrl")
                .json_body(json!({"fileId":"new","uploadId":"upload",
                    "partInfos":[{"partNumber":101,"partSize":1,"parallelHashCtx":{"partOffset":100}}],
                    "commonAccountInfo":{"account":config.account,"accountType":1}}));
            then.json_body(json!({"success":true,"data":{"partInfos":[{"partNumber":101,"uploadUrl":server.url("/tail")}]}}));
        });
        let complete = server.mock(|when, then| {
            when.path("/file/complete");
            then.json_body(json!({"success":true}));
        });
        let initial: Vec<_> = (1..=100)
            .map(|part_number| crate::models::upload::PersonalPartInfo {
                part_number,
                upload_url: server.url("/initial"),
            })
            .collect();
        let client = HttpClientWrapper::new().unwrap();
        let personal = PersonalClient::with_host(
            PersonalConfig::new(&config).unwrap(),
            server.base_url(),
            &client,
            ListingRetry::None,
        );
        upload_parts(UploadPartsParams {
            personal: &personal,
            local_path: source.path(),
            parent_file_id: "/",
            upload_id: "upload",
            file_id: "new",
            layout: UploadLayout::new(101, 1).unwrap(),
            content_hash: "fictional-hash",
            initial_parts: &initial,
            pb: None,
        })
        .await
        .unwrap();
        part.assert_calls(100);
        tail.assert_calls(1);
        first_reissue.assert_calls(0);
        urls.assert_calls(1);
        complete.assert_calls(1);
    }

    #[tokio::test]
    async fn truncated_local_file_never_uploads_a_partial_part_or_completes() {
        let server = MockServer::start();
        let config = crate::config::Config::default();
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), b"x").unwrap();
        let urls = server.mock(|when, then| {
            when.method(POST).path("/file/getUploadUrl");
            then.json_body(json!({"success":true,"data":{"partInfos":[{"partNumber":1,"uploadUrl":server.url("/part")}]}}));
        });
        let part = server.mock(|when, then| {
            when.method(PUT).path("/part");
            then.status(200);
        });
        let complete = server.mock(|when, then| {
            when.path("/file/complete");
            then.json_body(json!({"success":true}));
        });
        let client = HttpClientWrapper::new().unwrap();
        let personal = PersonalClient::with_host(
            PersonalConfig::new(&config).unwrap(),
            server.base_url(),
            &client,
            ListingRetry::None,
        );
        let error = upload_parts(UploadPartsParams {
            personal: &personal,
            local_path: source.path(),
            parent_file_id: "/",
            upload_id: "upload",
            file_id: "new",
            layout: UploadLayout::new(2, 2).unwrap(),
            content_hash: "fictional-hash",
            initial_parts: &[crate::models::upload::PersonalPartInfo {
                part_number: 1,
                upload_url: server.url("/part"),
            }],
            pb: None,
        })
        .await
        .unwrap_err();
        assert!(
            matches!(error, ClientError::Io(e) if e.kind() == std::io::ErrorKind::UnexpectedEof)
        );
        urls.assert_calls(0);
        part.assert_calls(0);
        complete.assert_calls(0);
    }
    // ---- 上传路径重试：最小化的假云盘，按端点注入"前 N 次失败" ----

    use std::{
        collections::HashMap as Map,
        io::{Read as _, Write as _},
        net::TcpListener,
        sync::{Arc, Mutex},
        thread,
    };

    /// 假云盘：记录每个端点的请求次数，并可按端点注入前 N 次失败。
    struct RetryCloud {
        base: String,
        counts: Arc<Mutex<Map<String, usize>>>,
    }

    impl RetryCloud {
        fn start(failures: &[(&str, usize)], failure_code: &'static str) -> Self {
            Self::spawn(failures, failure_code, false, Vec::new())
        }

        /// 第一次 `/file/complete` 已提交但响应丢失，之后重放返回会话不存在；
        /// `/file/list` 返回给定条目，用于完成上传后的只读复核。
        fn start_committed_complete(listed_items: Vec<serde_json::Value>) -> Self {
            Self::spawn(&[], "", true, listed_items)
        }

        fn spawn(
            failures: &[(&str, usize)],
            failure_code: &'static str,
            committed_complete: bool,
            listed_items: Vec<serde_json::Value>,
        ) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let base = format!("http://{}", listener.local_addr().expect("addr"));
            let counts: Arc<Mutex<Map<String, usize>>> = Arc::default();
            let remaining: Arc<Mutex<Map<String, usize>>> = Arc::new(Mutex::new(
                failures
                    .iter()
                    .map(|(path, count)| ((*path).to_owned(), *count))
                    .collect(),
            ));
            let listed_items = Arc::new(Mutex::new(listed_items));
            let worker_base = base.clone();
            let worker_counts = Arc::clone(&counts);
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    let base = worker_base.clone();
                    let counts = Arc::clone(&worker_counts);
                    let remaining = Arc::clone(&remaining);
                    let listed_items = Arc::clone(&listed_items);
                    thread::spawn(move || {
                        serve_one(
                            stream,
                            &base,
                            &counts,
                            &remaining,
                            failure_code,
                            committed_complete,
                            &listed_items,
                        )
                    });
                }
            });
            Self { base, counts }
        }

        fn count(&self, path: &str) -> usize {
            *self.counts.lock().unwrap().get(path).unwrap_or(&0)
        }
    }

    fn serve_one(
        mut stream: std::net::TcpStream,
        base: &str,
        counts: &Mutex<Map<String, usize>>,
        remaining: &Mutex<Map<String, usize>>,
        failure_code: &str,
        committed_complete: bool,
        listed_items: &Mutex<Vec<serde_json::Value>>,
    ) {
        let Some((method, path, body)) = read_request(&mut stream) else {
            return;
        };
        *counts.lock().unwrap().entry(path.clone()).or_default() += 1;
        let failed = {
            let mut remaining = remaining.lock().unwrap();
            remaining.get_mut(&path).map(|left| {
                if *left > 0 {
                    *left -= 1;
                    true
                } else {
                    false
                }
            })
        }
        .unwrap_or(false);
        if path == "/part" {
            if failed {
                return;
            }
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
        if path == "/file/create" && failed {
            let body = json!({
                "success": false,
                "code": failure_code,
                "message": "系统服务调用超时(00010015)",
            })
            .to_string();
            let header = format!(
                "HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: {}
Connection: close

",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(body.as_bytes());
            return;
        }
        let response = match path.as_str() {
            "/file/list" => {
                let items = listed_items.lock().unwrap().clone();
                json!({"success": true, "data": {"items": items, "nextPageCursor": ""}})
            }
            "/file/create" => {
                let parts: Vec<serde_json::Value> = (1..=100)
                    .map(
                        |number| json!({"partNumber": number, "uploadUrl": format!("{base}/part")}),
                    )
                    .collect();
                json!({
                    "success": true,
                    "code": "0",
                    "data": {
                        "fileId": "new-file",
                        "fileName": "pack.bin",
                        "uploadId": "upload-1",
                        "partInfos": parts,
                    }
                })
            }
            "/file/getUploadUrl" => {
                if failed {
                    json!({"success": false, "code": failure_code, "message": "系统服务调用超时(00010015)"})
                } else {
                    let parts: Vec<serde_json::Value> = body["partInfos"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|part| {
                            json!({
                                "partNumber": part["partNumber"],
                                "uploadUrl": format!("{base}/part"),
                            })
                        })
                        .collect();
                    json!({"success": true, "data": {"partInfos": parts}})
                }
            }
            "/file/complete" => {
                if committed_complete {
                    let calls = *counts.lock().unwrap().get("/file/complete").unwrap_or(&0);
                    if calls == 1 {
                        // 服务端已提交，但故意不返回响应，模拟响应丢失。
                        return;
                    }
                    json!({"success": false, "code": "04000010", "message": "资源不存在(00010010)"})
                } else if failed {
                    json!({"success": false, "code": failure_code, "message": "系统服务调用超时(00010015)"})
                } else {
                    json!({"success": true})
                }
            }
            _ => json!({"success": false, "message": format!("unexpected {method} {path}")}),
        };
        let body = response.to_string();
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(header.as_bytes());
        let _ = stream.write_all(body.as_bytes());
    }

    fn read_request(
        stream: &mut std::net::TcpStream,
    ) -> Option<(String, String, serde_json::Value)> {
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .ok()?;
        let mut data = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let read = stream.read(&mut chunk).ok()?;
            if read == 0 {
                return None;
            }
            data.extend_from_slice(&chunk[..read]);
            let Some(head_end) = data.windows(4).position(|window| window == b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&data[..head_end]).to_string();
            let length = head
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(str::trim)
                        .and_then(|value| value.parse::<usize>().ok())
                })
                .unwrap_or(0);
            let body_start = head_end + 4;
            while data.len() < body_start + length {
                let read = stream.read(&mut chunk).ok()?;
                if read == 0 {
                    return None;
                }
                data.extend_from_slice(&chunk[..read]);
            }
            let request_line = head.lines().next()?.to_owned();
            let mut parts = request_line.split_whitespace();
            let method = parts.next()?.to_owned();
            let path = parts.next()?.to_owned();
            let body = serde_json::from_slice(&data[body_start..body_start + length])
                .unwrap_or(serde_json::Value::Null);
            return Some((method, path, body));
        }
    }

    fn retry_personal<'a>(
        cloud: &'a RetryCloud,
        client: &'a HttpClientWrapper,
        config: &'a crate::config::Config,
    ) -> PersonalClient<'a> {
        PersonalClient::with_host(
            PersonalConfig::new(config).unwrap(),
            cloud.base.clone(),
            client,
            ListingRetry::None,
        )
    }

    /// 完成上传连续两次云侧超时后重试成功；创建上传只调用一次。
    #[tokio::test]
    async fn complete_upload_retries_transient_cloud_timeout() {
        let cloud = RetryCloud::start(&[("/file/complete", 2)], "04000015");
        let config = crate::config::Config::default();
        let client = HttpClientWrapper::new().unwrap();
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), vec![b'x'; 17]).unwrap();
        let personal = retry_personal(&cloud, &client, &config);
        let receipt =
            super::transfer_to_parent(&personal, source.path(), "/", "pack.bin", 17, None)
                .await
                .expect("重试后应成功");
        assert_eq!(receipt.id, "new-file");
        assert_eq!(cloud.count("/file/create"), 1, "创建上传不重试");
        assert_eq!(cloud.count("/file/complete"), 3, "1 次首次 + 2 次重试");
    }

    /// 非登记的业务码不重试，原样失败。
    #[tokio::test]
    async fn complete_upload_does_not_retry_business_error() {
        let cloud = RetryCloud::start(&[("/file/complete", 9)], "04010319");
        let config = crate::config::Config::default();
        let client = HttpClientWrapper::new().unwrap();
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), vec![b'x'; 17]).unwrap();
        let personal = retry_personal(&cloud, &client, &config);
        let error = super::transfer_to_parent(&personal, source.path(), "/", "pack.bin", 17, None)
            .await
            .unwrap_err();
        assert!(
            matches!(error, ClientError::Api(_)),
            "应为普通业务错误: {error}"
        );
        assert_eq!(cloud.count("/file/complete"), 1);
    }

    /// 分片 PUT 传输中断后重试成功。
    #[tokio::test]
    async fn upload_part_retries_after_connection_drop() {
        let cloud = RetryCloud::start(&[("/part", 1)], "04000015");
        let config = crate::config::Config::default();
        let client = HttpClientWrapper::new().unwrap();
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), vec![b'x'; 17]).unwrap();
        let personal = retry_personal(&cloud, &client, &config);
        super::transfer_to_parent(&personal, source.path(), "/", "pack.bin", 17, None)
            .await
            .expect("分片重试后应成功");
        assert_eq!(cloud.count("/part"), 2, "1 次中断 + 1 次成功");
        assert_eq!(cloud.count("/file/create"), 1);
    }

    /// 取分片地址失败后重试成功（第 101 片需要重新取地址）。
    #[tokio::test]
    async fn upload_urls_retries_transient_cloud_timeout() {
        let cloud = RetryCloud::start(&[("/file/getUploadUrl", 1)], "04000015");
        let config = crate::config::Config {
            custom_upload_part_size: 1,
            ..Default::default()
        };
        let client = HttpClientWrapper::new().unwrap();
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), vec![b'x'; 101]).unwrap();
        let personal = retry_personal(&cloud, &client, &config);
        super::transfer_to_parent(&personal, source.path(), "/", "pack.bin", 101, None)
            .await
            .expect("取地址重试后应成功");
        assert_eq!(cloud.count("/file/getUploadUrl"), 2, "1 次失败 + 1 次成功");
        assert_eq!(cloud.count("/part"), 101);
    }

    /// 创建上传遇到云侧超时也不重试：每次调用都会新建文件条目。
    #[tokio::test]
    async fn create_upload_is_never_retried() {
        let cloud = RetryCloud::start(&[("/file/create", 9)], "04000015");
        let config = crate::config::Config::default();
        let client = HttpClientWrapper::new().unwrap();
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), vec![b'x'; 17]).unwrap();
        let personal = retry_personal(&cloud, &client, &config);
        let error = super::transfer_to_parent(&personal, source.path(), "/", "pack.bin", 17, None)
            .await
            .unwrap_err();
        assert_eq!(cloud.count("/file/create"), 1, "创建上传只调用一次");
        assert!(format!("{error}").contains("创建上传任务失败"), "{error}");
    }

    /// 第一次完成上传已提交但响应丢失，重放返回会话不存在：只读复核命中后按成功处理。
    #[tokio::test]
    async fn completed_upload_lost_response_is_confirmed_by_listing() {
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), vec![b'x'; 17]).unwrap();
        let hash = crate::utils::crypto::calc_file_sha256(source.path()).unwrap();
        let cloud = RetryCloud::start_committed_complete(vec![json!({
            "fileId": "new-file",
            "name": "pack.bin",
            "type": "file",
            "size": 17,
            "contentHash": hash,
            "contentHashAlgorithm": "SHA256",
        })]);
        let config = crate::config::Config::default();
        let client = HttpClientWrapper::new().unwrap();
        let personal = retry_personal(&cloud, &client, &config);
        let receipt =
            super::transfer_to_parent(&personal, source.path(), "/", "pack.bin", 17, None)
                .await
                .expect("只读复核确认已提交后应成功");
        assert_eq!(receipt.id, "new-file");
        assert_eq!(
            cloud.count("/file/complete"),
            2,
            "1 次已提交但断连 + 1 次重放失败"
        );
        assert_eq!(cloud.count("/file/list"), 1, "失败后只读复核一次");
    }

    /// 复核列表里没有同一 fileId 的匹配条目时，保留原始失败。
    #[tokio::test]
    async fn unconfirmed_completed_upload_reports_original_failure() {
        let source = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(source.path(), vec![b'x'; 17]).unwrap();
        let cloud = RetryCloud::start_committed_complete(Vec::new());
        let config = crate::config::Config::default();
        let client = HttpClientWrapper::new().unwrap();
        let personal = retry_personal(&cloud, &client, &config);
        let error = super::transfer_to_parent(&personal, source.path(), "/", "pack.bin", 17, None)
            .await
            .unwrap_err();
        assert!(
            matches!(error, ClientError::Retried { attempts: 1, .. }),
            "应保留重放失败的原始错误: {error}"
        );
        assert_eq!(cloud.count("/file/complete"), 2);
        assert_eq!(cloud.count("/file/list"), 1);
    }
}
