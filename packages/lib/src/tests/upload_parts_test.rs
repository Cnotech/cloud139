use super::{UploadPartsParams, UploadSource, upload_parts};
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::personal::PersonalConfig;
use crate::error::ClientError;
use crate::models::upload::UploadLayout;
use crate::services::upload::LocalUpload;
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
        source: UploadSource::Path(source.path()),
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
        source: UploadSource::Path(source.path()),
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
        matches!(error, ClientError {detail:crate::ClientErrorDetail::Io(e), ..} if e.kind() == std::io::ErrorKind::UnexpectedEof)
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
    /// `/file/get` 返回给定条目，用于完成上传后的只读复核。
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
        let _ =
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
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
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(header.as_bytes());
        let _ = stream.write_all(body.as_bytes());
        return;
    }
    let response = match path.as_str() {
        // 流式上传在创建前仍需按名称查重，完成结果不确定时才按 ID 复核。
        "/file/list" => json!({"success":true,"data":{"items":[]}}),
        "/file/get" => {
            let items = listed_items.lock().unwrap();
            json!({"success": true, "data": items.first()})
        }
        "/file/create" => {
            let parts: Vec<serde_json::Value> = (1..=100)
                .map(|number| json!({"partNumber": number, "uploadUrl": format!("{base}/part")}))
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

fn read_request(stream: &mut std::net::TcpStream) -> Option<(String, String, serde_json::Value)> {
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

async fn transfer_pack(
    personal: &PersonalClient<'_>,
    path: &std::path::Path,
    size: i64,
) -> Result<super::UploadReceipt, ClientError> {
    super::transfer_to_parent(
        personal,
        LocalUpload::uncached(path),
        "/",
        "pack.bin",
        size,
        None,
    )
    .await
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
    let receipt = transfer_pack(&personal, source.path(), 17)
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
    let error = transfer_pack(&personal, source.path(), 17)
        .await
        .unwrap_err();
    assert!(
        matches!(
            error,
            ClientError {
                detail: crate::ClientErrorDetail::Api(_),
                ..
            }
        ),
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
    transfer_pack(&personal, source.path(), 17)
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
    transfer_pack(&personal, source.path(), 101)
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
    let error = transfer_pack(&personal, source.path(), 17)
        .await
        .unwrap_err();
    assert_eq!(cloud.count("/file/create"), 1, "创建上传只调用一次");
    assert!(format!("{error}").contains("创建上传任务失败"), "{error}");
}

/// 第一次完成上传已提交但响应丢失，重放返回会话不存在：只读复核命中后按成功处理。
#[tokio::test]
async fn completed_upload_lost_response_is_confirmed_by_id() {
    let source = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(source.path(), vec![b'x'; 17]).unwrap();
    let hash = crate::utils::crypto::calc_file_sha256(source.path()).unwrap();
    let cloud = RetryCloud::start_committed_complete(vec![json!({
        "fileId": "new-file",
        "name": "saved.bin",
        "parentFileId": "/",
        "type": "file",
        "size": 17,
        "contentHash": hash,
        "contentHashAlgorithm": "SHA256",
    })]);
    let config = crate::config::Config::default();
    let client = HttpClientWrapper::new().unwrap();
    let personal = retry_personal(&cloud, &client, &config);
    let receipt = transfer_pack(&personal, source.path(), 17)
        .await
        .expect("只读复核确认已提交后应成功");
    assert_eq!(receipt.id, "new-file");
    assert_eq!(
        cloud.count("/file/complete"),
        2,
        "1 次已提交但断连 + 1 次重放失败"
    );
    assert_eq!(receipt.name.as_deref(), Some("saved.bin"));
    assert_eq!(cloud.count("/file/list"), 0);
    assert_eq!(cloud.count("/file/get"), 1, "失败后只读复核一次");
}

/// 按 ID 复核缺少条目详情时，保留原始失败。
#[tokio::test]
async fn unconfirmed_completed_upload_reports_original_failure() {
    let source = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(source.path(), vec![b'x'; 17]).unwrap();
    let cloud = RetryCloud::start_committed_complete(Vec::new());
    let config = crate::config::Config::default();
    let client = HttpClientWrapper::new().unwrap();
    let personal = retry_personal(&cloud, &client, &config);
    let error = transfer_pack(&personal, source.path(), 17)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), crate::ClientErrorKind::OutcomeUnknown);
    assert!(error.retries() == 1, "应保留重放失败的原始错误: {error}");
    assert_eq!(cloud.count("/file/complete"), 2);
    assert_eq!(cloud.count("/file/get"), 1);
}

#[tokio::test]
async fn retry_sequential_part_without_rereading_source() {
    use sha2::{Digest, Sha256};
    let cloud = RetryCloud::start(&[("/part", 1)], "04000015");
    let config = crate::Config {
        personal_cloud_host: Some(cloud.base.clone()),
        ..Default::default()
    };
    let client = crate::Cloud139::new(config).unwrap();
    let bytes = b"sequential";
    let hash = hex::encode(Sha256::digest(bytes));
    client
        .personal()
        .upload_stream(
            "/pack.bin",
            bytes.as_slice(),
            bytes.len() as u64,
            &hash,
            Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(cloud.count("/part"), 2);
    assert_eq!(cloud.count("/file/list"), 1);
    assert_eq!(cloud.count("/file/get"), 0);
    assert_eq!(cloud.count("/file/create"), 1);
    assert_eq!(cloud.count("/file/complete"), 1);
}
