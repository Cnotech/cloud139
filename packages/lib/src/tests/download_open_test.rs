//! `open_file` 流式下载的 mock 测试。

use crate::Cloud139;
use crate::config::Config;
use crate::error::ClientError;
use bytes::Bytes;
use futures_util::Stream;
use httpmock::{Mock, MockServer, prelude::*};
use serde_json::json;
use std::future::poll_fn;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::pin::Pin;
use std::thread;

type Body = Pin<Box<dyn Stream<Item = Result<Bytes, ClientError>> + Send>>;

fn config(server: &MockServer) -> Config {
    Config {
        personal_cloud_host: Some(server.base_url()),
        ..Config::default()
    }
}

fn list_mock<'a>(server: &'a MockServer, parent: &str, items: serde_json::Value) -> Mock<'a> {
    server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .json_body_includes(json!({ "parentFileId": parent }).to_string());
        then.json_body(json!({ "success": true, "data": { "items": items } }));
    })
}

fn link_mock<'a>(server: &'a MockServer, blob_url: String) -> Mock<'a> {
    server.mock(|when, then| {
        when.method(POST)
            .path("/file/getDownloadUrl")
            .json_body(json!({ "fileId": "f1" }));
        then.json_body(json!({ "success": true, "data": { "url": blob_url } }));
    })
}

fn file_entry() -> serde_json::Value {
    json!([{ "fileId": "f1", "name": "a.bin", "type": "file", "size": 10 }])
}

/// 读完整个流并拼接字节，流中途出错时 panic（错误场景见专门的测试）。
async fn drain(body: &mut Body) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        match poll_fn(|cx| body.as_mut().poll_next(cx)).await {
            Some(Ok(chunk)) => bytes.extend_from_slice(&chunk),
            Some(Err(error)) => panic!("流不应出错: {error}"),
            None => return bytes,
        }
    }
}

async fn open_test_file(server: &MockServer, range: Option<(u64, u64)>) -> crate::OpenedFile {
    let _root = list_mock(server, "/", file_entry());
    let _link = link_mock(server, server.url("/blob"));
    let blob = server.mock(|when, then| {
        when.method(GET).path("/blob");
        then.status(200).body("0123456789");
    });
    let opened = Cloud139::new(config(server))
        .expect("client")
        .open_file("/a.bin", range)
        .await
        .expect("open");
    blob.assert_calls(1);
    opened
}

/// 带 Range 的请求确实把闭区间转换为 `Range: bytes=start-end` 头。
#[tokio::test]
async fn ranged_open_sends_the_range_header() {
    let server = MockServer::start();
    let _root = list_mock(&server, "/", file_entry());
    let _link = link_mock(&server, server.url("/blob"));
    // 只有 Range 头精确匹配才返回分段；头缺失或取值不同时客户端只会拿到 404。
    let blob = server.mock(|when, then| {
        when.method(GET).path("/blob").header("Range", "bytes=2-5");
        then.status(206)
            .header("Content-Range", "bytes 2-5/10")
            .body("2345");
    });

    let mut opened = Cloud139::new(config(&server))
        .expect("client")
        .open_file("/a.bin", Some((2, 5)))
        .await
        .expect("open");
    assert!(opened.partial, "206 应映射为分段");
    assert_eq!(opened.content_length, 4, "分段长度即该段长度");
    let bytes = drain(&mut opened.body).await;
    assert_eq!(bytes, b"2345");
    blob.assert_calls(1);
}

/// 云端忽略 Range 返回 200 时，`partial` 必须为 `false` 且长度是整文件长度。
#[tokio::test]
async fn ignored_range_maps_to_partial_false() {
    let server = MockServer::start();
    let mut opened = open_test_file(&server, Some((2, 5))).await;
    assert!(!opened.partial);
    assert_eq!(opened.content_length, 10);
    let bytes = drain(&mut opened.body).await;
    assert_eq!(bytes, b"0123456789");
}

/// 整文件请求得到 200，`partial` 为 `false`。
#[tokio::test]
async fn whole_file_open_maps_to_partial_false() {
    let server = MockServer::start();
    let mut opened = open_test_file(&server, None).await;
    assert!(!opened.partial);
    assert_eq!(opened.content_length, 10);
    let bytes = drain(&mut opened.body).await;
    assert_eq!(bytes, b"0123456789");
}

/// 非 200/206 的成功状态视为错误。
#[tokio::test]
async fn unexpected_status_is_an_error() {
    let server = MockServer::start();
    let _root = list_mock(&server, "/", file_entry());
    let _link = link_mock(&server, server.url("/blob"));
    let blob = server.mock(|when, then| {
        when.method(GET).path("/blob");
        then.status(204);
    });

    let error = Cloud139::new(config(&server))
        .expect("client")
        .open_file("/a.bin", None)
        .await
        .err()
        .expect("204 不应被当作下载内容");
    assert!(
        error.to_string().contains("HTTP 204"),
        "意外的错误: {error}"
    );
    blob.assert_calls(1);
}

/// 根目录与目录不能打开；不存在的路径按文件不存在处理。
#[tokio::test]
async fn root_directories_and_missing_paths_cannot_be_opened() {
    let server = MockServer::start();
    let root = list_mock(
        &server,
        "/",
        json!([{ "fileId": "d1", "name": "docs", "type": "folder" }]),
    );
    let cloud = Cloud139::new(config(&server)).expect("client");

    assert!(matches!(
        cloud.open_file("/", None).await,
        Err(ClientError::CannotOperateOnRoot)
    ));
    let error = cloud
        .open_file("/docs", None)
        .await
        .err()
        .expect("目录不能打开");
    assert!(error.to_string().contains("不是文件"), "{error}");
    assert!(matches!(
        cloud.open_file("/missing.bin", None).await,
        Err(ClientError::FileNotFound)
    ));
    root.assert_calls(2);
}

/// Content-Length 的兜底顺序：响应头 → 列表大小（整文件）→ 区间长度（分段）。
#[test]
fn content_length_falls_back_without_response_header() {
    use crate::client::api::personal::transfer::resolve_content_length;

    assert_eq!(resolve_content_length(Some(7), Some(9), None), Some(7));
    assert_eq!(resolve_content_length(None, Some(10), None), Some(10));
    assert_eq!(resolve_content_length(None, None, Some((2, 5))), Some(4));
    assert_eq!(resolve_content_length(None, None, None), None);
}

/// 只发一半 body 就关闭连接的 CDN 替身，用于模拟流中途断开。
fn spawn_truncated_server(body: &'static [u8]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let half = body.len() / 2;
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(header.as_bytes());
        let _ = stream.write_all(&body[..half]);
        let _ = stream.flush();
    });
    format!("http://{addr}")
}

/// 流中途断开产生的错误不得泄漏带签名的下载地址。
#[tokio::test]
async fn truncated_stream_error_hides_the_signed_url() {
    let cdn = spawn_truncated_server(b"0123456789");
    let server = MockServer::start();
    let _root = list_mock(&server, "/", file_entry());
    let _link = link_mock(&server, cdn);

    let opened = Cloud139::new(config(&server))
        .expect("client")
        .open_file("/a.bin", None)
        .await
        .expect("open");
    let mut body = opened.body;
    let mut received = 0;
    let error = loop {
        match poll_fn(|cx| body.as_mut().poll_next(cx)).await {
            Some(Ok(chunk)) => received += chunk.len(),
            Some(Err(error)) => break error,
            None => panic!("截断的响应体应当报错而不是提前结束"),
        }
    };
    assert_eq!(received, 5, "应先收到前半段再报错");
    let message = error.to_string();
    assert!(
        !message.contains("http"),
        "错误信息不得包含下载地址: {message}"
    );
    assert!(
        !message.contains("127.0.0.1"),
        "错误信息不得包含下载地址: {message}"
    );
}
