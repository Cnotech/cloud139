//! 只使用回环地址验证 CDN 协议、错误和流式读取。
use cloud139::{ClientError, Cloud139, Config, OpenFileOptions, OpenedFile};
use futures_util::{Stream, StreamExt};
use httpmock::prelude::*;
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
};

fn client(server: &MockServer, url: &str, size: Option<u64>) -> Cloud139 {
    server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"a","name":"a","type":"file","size":size},
            {"fileId":"d","name":"d","type":"folder"}
        ]}}));
    });
    server.mock(|when, then| {
        when.method(POST)
            .path("/file/getDownloadUrl")
            .json_body(json!({"fileId":"a"}));
        then.json_body(
            json!({"success":true,"data":{"url":format!("{url}?signature=private-test")}}),
        );
    });
    Cloud139::new({
        let mut cfg = Config::default();
        cfg.personal_cloud_host = Some(server.base_url());
        cfg
    })
    .unwrap()
}

async fn read(mut file: OpenedFile) -> Vec<u8> {
    fn check<T: Stream<Item = Result<bytes::Bytes, ClientError>> + Send + Unpin + 'static>(_: &T) {}
    check(&file);
    let mut bytes = Vec::new();
    while let Some(chunk) = file.next().await {
        bytes.extend_from_slice(&chunk.unwrap());
    }
    bytes
}

#[tokio::test]
async fn download_url_resolves_only_files_without_opening_the_link() {
    let server = MockServer::start();
    let url = server.url("/blob");
    let account = client(&server, &url, None);
    let cloud = account.personal();
    let content = server.mock(|when, then| {
        when.path("/blob");
        then.status(403);
    });
    assert_eq!(
        cloud.download_url("/dir/../a").await.unwrap(),
        format!("{url}?signature=private-test")
    );
    assert!(matches!(
        cloud.download_url("/").await,
        Err(ClientError::CannotOperateOnRoot)
    ));
    assert!(matches!(
        cloud.download_url("/missing").await,
        Err(ClientError::FileNotFound)
    ));
    assert!(
        cloud
            .download_url("/d")
            .await
            .unwrap_err()
            .to_string()
            .contains("不是文件")
    );
    content.assert_calls(0);
}

#[tokio::test]
async fn download_url_by_id_skips_path_lookup_without_opening_the_link() {
    let server = MockServer::start();
    let url = server.url("/blob");
    let listing = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"a","name":"a","type":"file","size":4}
        ]}}));
    });
    let link = server.mock(|when, then| {
        when.method(POST)
            .path("/file/getDownloadUrl")
            .json_body(json!({"fileId":"a"}));
        then.json_body(
            json!({"success":true,"data":{"url":format!("{url}?signature=private-test")}}),
        );
    });
    let content = server.mock(|when, then| {
        when.path("/blob");
        then.status(403);
    });
    let account = Cloud139::new({
        let mut cfg = Config::default();
        cfg.personal_cloud_host = Some(server.base_url());
        cfg
    })
    .unwrap();
    let cloud = account.personal();
    let mut pages = cloud.list_pages("/").await.unwrap();
    let id = pages.next_page().await.unwrap().unwrap()[0]
        .id
        .clone()
        .unwrap();
    listing.assert_calls(1);
    assert_eq!(
        cloud.download_url_by_id(&id).await.unwrap(),
        format!("{url}?signature=private-test")
    );
    listing.assert_calls(1);
    link.assert_calls(1);
    content.assert_calls(0);
}

#[tokio::test]
async fn sends_single_ranges_and_uses_response_metadata() {
    for (options, header) in [
        (OpenFileOptions::range(8..=15), "bytes=8-15"),
        (OpenFileOptions::from_offset(8), "bytes=8-"),
        (OpenFileOptions::suffix(2), "bytes=-2"),
    ] {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET)
                .path("/blob")
                .header("range", header)
                .header("accept-encoding", "identity");
            then.status(206)
                .header("content-range", "bytes 8-9/10")
                .body("89");
        });
        let file = client(&server, &server.url("/blob"), Some(11))
            .personal()
            .open_file_with_options("/a", options)
            .await
            .unwrap();
        assert!(file.is_partial());
        assert_eq!(file.content_length(), Some(2));
        assert_eq!(file.total_size(), Some(10));
        let range = file.content_range().unwrap();
        assert_eq!((range.start, range.end), (8, 9));
        assert_eq!(read(file).await, b"89");
    }
}

#[tokio::test]
async fn validates_paths_and_ranges_before_downloading() {
    let server = MockServer::start();
    let requests = server.mock(|when, then| {
        when.any_request();
        then.status(500);
    });
    let account = Cloud139::new({
        let mut cfg = Config::default();
        cfg.personal_cloud_host = Some(server.base_url());
        cfg
    })
    .unwrap();
    let cloud = account.personal();
    assert!(matches!(
        cloud.open_file("/").await,
        Err(ClientError::CannotOperateOnRoot)
    ));
    for options in [
        OpenFileOptions::range(std::ops::RangeInclusive::new(2, 1)),
        OpenFileOptions::suffix(0),
    ] {
        assert!(matches!(
            cloud.open_file_with_options("/a", options).await,
            Err(ClientError::InvalidRange)
        ));
    }
    requests.assert_calls(0);
    let server = MockServer::start();
    let account = client(&server, &server.url("/blob"), None);
    let cloud = account.personal();
    assert!(matches!(
        cloud.open_file("/missing").await,
        Err(ClientError::FileNotFound)
    ));
    assert!(
        cloud
            .open_file("/d")
            .await
            .unwrap_err()
            .to_string()
            .contains("不是文件")
    );
}

#[tokio::test]
async fn rejects_invalid_partial_responses_and_redacts_errors() {
    for (status, span) in [
        (206, ""),
        (206, "bytes 1-2/10"),
        (206, "bytes 2-3/3"),
        (206, "bytes 2-5/10"),
        (206, "bytes 2-1/10"),
        (206, "bytes 2-3/+10"),
        (204, ""),
        (403, ""),
        (416, "bytes */10"),
    ] {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/blob");
            let then = then.status(status).body("23");
            if !span.is_empty() {
                then.header("Content-Range", span);
            }
        });
        let account = client(&server, &server.url("/blob"), None);
        let cloud = account.personal();
        let err = cloud
            .open_file_with_options("/a", OpenFileOptions::range(2..=5))
            .await
            .unwrap_err();
        assert!(!format!("{err:?} {err}").contains("private-test"));
        if status == 416 {
            assert!(matches!(
                err,
                ClientError::RangeNotSatisfiable {
                    total_size: Some(10),
                    ..
                }
            ));
        } else if status == 403 {
            assert_eq!(err.http_status(), Some(403));
        } else {
            assert!(matches!(err, ClientError::Api(_)));
        }
    }
}

// 直接写 HTTP 响应，避免 mock 自动补上长度头。
fn cdn(reply: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut buf = [0; 4096];
        let mut used = 0;
        while !buf[..used].windows(4).any(|w| w == b"\r\n\r\n") {
            let n = socket.read(&mut buf[used..]).unwrap();
            assert!(n > 0);
            used += n;
        }
        socket.write_all(reply.as_bytes()).unwrap();
    });
    format!("http://{addr}/file")
}

#[tokio::test]
async fn missing_length_uses_actual_response_not_requested_span() {
    for size in [Some(10), None] {
        let server = MockServer::start();
        let url = cdn("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n0123456789");
        let file = client(&server, &url, size)
            .personal()
            .open_file_with_options("/a", OpenFileOptions::range(2..=5))
            .await
            .unwrap();
        assert!(!file.is_partial());
        assert_eq!(file.content_length(), size);
        assert_eq!(read(file).await, b"0123456789");
    }
    let server = MockServer::start();
    let url = cdn(
        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 8-9/10\r\nConnection: close\r\n\r\n89",
    );
    let file = client(&server, &url, None)
        .personal()
        .open_file_with_options("/a", OpenFileOptions::range(8..=15))
        .await
        .unwrap();
    assert_eq!(file.content_length(), Some(2));
    assert_eq!(read(file).await, b"89");
}

#[tokio::test]
async fn stream_reports_truncation_once_without_url() {
    for reply in [
        "HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nabc",
        "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nabc",
    ] {
        let server = MockServer::start();
        let mut file = client(&server, &cdn(reply), Some(10))
            .personal()
            .open_file("/a")
            .await
            .unwrap();
        let mut received = Vec::new();
        let err = loop {
            match file.next().await.unwrap() {
                Ok(chunk) => received.extend_from_slice(&chunk),
                Err(err) => break err,
            }
        };
        assert_eq!(received, b"abc");
        assert!(!format!("{err:?} {err}").contains("private-test"));
        assert!(file.next().await.is_none());
    }
}
