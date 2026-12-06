//! sync 的请求级重试：列表断连一次后就地重试，整轮不中断。
//!
//! 实际使用中出现过的现象：`error sending request ... /file/list` → 整轮失败。
//! 现在同一个分页请求会自己重试，日志里看到「操作失败，N 秒后重试」后继续往下走。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// 第一次请求直接断连（模拟真实网络里的 `error sending request`），之后返回空列表。
fn spawn_flaky_server() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);

    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            let n = counter.fetch_add(1, Ordering::SeqCst);

            // 第一次直接断开连接（模拟真实断连），不返回任何响应
            if n == 0 {
                drop(stream);
                continue;
            }

            let (status, body) = (
                "200 OK",
                r#"{"success":true,"code":"0000","data":{"items":[],"nextPageCursor":""}}"#,
            );

            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });

    (format!("http://{addr}"), hits)
}

fn write_config(dir: &std::path::Path, host: &str) -> std::path::PathBuf {
    let path = dir.join("cloud139rc.toml");
    let content = format!(
        "authorization = \"test-authorization\"\naccount = \"13800138000\"\nstorage_type = \"personal_new\"\npersonal_cloud_host = \"{host}\"\ntoken_expire_time = 9999999999999\n"
    );
    std::fs::write(&path, content).expect("write config");
    path
}

/// 列目录第一次断连、第二次 200：sync 应当就地重试并记录两次请求。
#[test]
fn sync_retries_list_request_and_succeeds() {
    let (host, hits) = spawn_flaky_server();
    let tmp = tempfile::tempdir().expect("tmp");
    let config = write_config(tmp.path(), &host);
    let empty_local = tmp.path().join("empty");
    std::fs::create_dir_all(&empty_local).expect("dir");
    let log = tmp.path().join("requests.log");

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cloud139"))
        .arg("--log-file")
        .arg(&log)
        .arg("-c")
        .arg(&config)
        .arg("sync")
        .arg(&empty_local)
        .arg("cloud:/")
        .output()
        .expect("run cloud139");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}{stderr}");
    assert_eq!(
        output.status.code(),
        Some(0),
        "断连一次后应重试成功，输出:\n{combined}"
    );
    // 日志里要能看到的那一行（这版 CLI 的日志走 stdout）
    assert!(
        combined.contains("操作失败") && combined.contains("重试"),
        "应当出现请求级重试日志，实际:\n{combined}"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "应当正好重试一次：首次断连 + 重试 200"
    );
    let log = std::fs::read_to_string(log).unwrap();
    assert_eq!(log.matches("event=http_request_start").count(), 2);
    assert_eq!(log.matches("event=http_request_end").count(), 2);
    assert!(log.contains("endpoint=/file/list status=200"));
    assert!(!combined.contains("event=http_request_start"));
}

/// 所有请求都返回同一段 JSON（验证确定性错误不重试）。
fn spawn_static_server(body: &'static str) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            counter.fetch_add(1, Ordering::SeqCst);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (format!("http://{addr}"), hits)
}

/// 完整但与模型不兼容的 JSON 是确定性错误：只请求一次，不重试。
#[test]
fn sync_does_not_retry_incompatible_json() {
    let (host, hits) = spawn_static_server(
        r#"{"success":true,"code":"0000","data":{"items":"not-a-list","nextPageCursor":""}}"#,
    );
    let tmp = tempfile::tempdir().expect("tmp");
    let config = write_config(tmp.path(), &host);
    let empty_local = tmp.path().join("empty");
    std::fs::create_dir_all(&empty_local).expect("dir");
    let log = tmp.path().join("requests.log");

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cloud139"))
        .arg("--log-file")
        .arg(&log)
        .arg("-c")
        .arg(&config)
        .arg("sync")
        .arg(&empty_local)
        .arg("cloud:/")
        .output()
        .expect("run cloud139");

    assert_eq!(
        output.status.code(),
        Some(2),
        "确定性解码错误应当直接失败（退出码 2）"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "解码错误不应重试，只应请求一次"
    );
    let log = std::fs::read_to_string(log).unwrap();
    assert_eq!(log.matches("event=http_request_start").count(), 1);
    assert_eq!(log.matches("event=http_request_end").count(), 1);
    assert!(log.contains("endpoint=/file/list status=200"));
    assert!(log.contains("outcome=decode_error"));
}
/// 前 failures 次 /file/list 返回云侧业务码，之后返回空列表。
fn spawn_business_error_server(failures: usize, code: &'static str) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            let n = counter.fetch_add(1, Ordering::SeqCst);
            let body = if n < failures {
                format!(
                    r#"{{"success":false,"code":"{code}","message":"系统服务调用超时(00010015)"}}"#
                )
            } else {
                r#"{"success":true,"code":"0000","data":{"items":[],"nextPageCursor":""}}"#
                    .to_owned()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (format!("http://{addr}"), hits)
}

/// 云侧“系统服务调用超时”是登记过的可重试业务码：列表失败一次后应就地重试。
#[test]
fn sync_retries_cloud_side_timeout_on_list_once() {
    let (host, hits) = spawn_business_error_server(1, "04000015");
    let tmp = tempfile::tempdir().expect("tmp");
    let config = write_config(tmp.path(), &host);
    let empty_local = tmp.path().join("empty");
    std::fs::create_dir_all(&empty_local).expect("dir");

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cloud139"))
        .arg("-c")
        .arg(&config)
        .arg("sync")
        .arg(&empty_local)
        .arg("cloud:/")
        .output()
        .expect("run cloud139");

    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(0), "重试后应成功: {combined}");
    assert_eq!(hits.load(Ordering::SeqCst), 2, "1 次超时 + 1 次成功");
    assert!(
        combined.contains("操作失败") && combined.contains("重试"),
        "{combined}"
    );
}

/// 没有登记的云侧业务码不重试：一次失败就结束，请求只有一次。
#[test]
fn sync_does_not_retry_non_retryable_business_code() {
    let (host, hits) = spawn_business_error_server(5, "04010319");
    let tmp = tempfile::tempdir().expect("tmp");
    let config = write_config(tmp.path(), &host);
    let empty_local = tmp.path().join("empty");
    std::fs::create_dir_all(&empty_local).expect("dir");

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cloud139"))
        .arg("-c")
        .arg(&config)
        .arg("sync")
        .arg(&empty_local)
        .arg("cloud:/")
        .output()
        .expect("run cloud139");

    assert_eq!(output.status.code(), Some(2), "扫描失败应退出 2");
    assert_eq!(hits.load(Ordering::SeqCst), 1, "不可重试的业务码只请求一次");
}

/// 第一次 `/file/list` 成功（空目录），之后都返回云侧超时。
fn spawn_failing_list_after_scan() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            let n = counter.fetch_add(1, Ordering::SeqCst);
            let body = if n == 0 {
                r#"{"success":true,"code":"0000","data":{"items":[],"nextPageCursor":""}}"#
            } else {
                r#"{"success":false,"code":"04000015","message":"系统服务调用超时(00010015)"}"#
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (format!("http://{addr}"), hits)
}

/// 初始扫描成功，随后上传预检的列表连续超时：失败报告要带实际重试次数。
///
/// 列表重试上限是 4（退避 2/4/8/16 秒），所以这条用例约需 30 秒。
#[test]
fn sync_reports_list_retry_count_when_upload_precheck_keeps_failing() {
    let (host, hits) = spawn_failing_list_after_scan();
    let tmp = tempfile::tempdir().expect("tmp");
    let config = write_config(tmp.path(), &host);
    let source = tmp.path().join("source");
    std::fs::create_dir_all(&source).expect("dir");
    std::fs::write(source.join("pack.bin"), b"payload").expect("file");

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cloud139"))
        .arg("-c")
        .arg(&config)
        .arg("sync")
        .arg(&source)
        .arg("cloud:/")
        .arg("--format")
        .arg("json")
        .output()
        .expect("run cloud139");

    assert_eq!(output.status.code(), Some(1), "上传失败应退出 1");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "stdout 应为一行 JSON: {}",
            String::from_utf8_lossy(&output.stdout)
        )
    });
    assert_eq!(report["failures"][0]["retries"], 4, "{report}");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        6,
        "扫描 1 次 + 预检 1 次 + 4 次重试"
    );
}
