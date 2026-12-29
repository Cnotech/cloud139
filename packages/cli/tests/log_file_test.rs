use cloud139::Config;
use httpmock::prelude::*;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::process::Command;

const AUTHORIZATION: &str = "fixture-private-authorization";
const REFRESH_TOKEN: &str = "fixture-private-refresh-token";
const SIGNATURE: &str = "fixture-private-signature";

fn command(root: &Path, host: String) -> Command {
    let profile = root.join("profile.toml");
    {
        let mut cfg = Config::default();
        cfg.account = "13800138000".into();
        cfg.storage_type = "personal_new".into();
        cfg.authorization = AUTHORIZATION.into();
        cfg.refresh_token = Some(REFRESH_TOKEN.into());
        cfg.personal_cloud_host = Some(host);
        cfg.token_expire_time = Some(i64::MAX);
        cfg
    }
    .save_to(&profile)
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_cloud139"));
    command.current_dir(root).arg("--config").arg(profile);
    command
}

#[test]
fn command_start_logs_version_once_before_validation_without_polluting_stdout() {
    let root = tempfile::tempdir().unwrap();
    for args in [
        &["login", "qrcode"][..],
        &["quota"],
        &["ls"],
        &["search", "file"],
        &["upload", "file"],
        &["download", "/file"],
        &["rm", "/file"],
        &["mkdir", "/dir"],
        &["mv", "/file", "/dir"],
        &["cp", "/file", "/dir"],
        &["rename", "/file", "name"],
        &["sync", "source", "cloud:/"],
    ] {
        let name = args[0];
        let log = root.path().join(format!("{name}.log"));
        let output = Command::new(env!("CARGO_BIN_EXE_cloud139"))
            .current_dir(root.path())
            .args([
                "-v",
                "debug",
                "--config",
                "missing.toml",
                "--format",
                "json",
                "--log-file",
            ])
            .arg(&log)
            .args(args)
            .output()
            .unwrap();
        assert!(
            !output.status.success() && output.stdout.is_empty(),
            "{name}: {output:?}"
        );
        let expected = format!(
            "命令启动 event=command_start command={name} version=v{}",
            env!("CARGO_PKG_VERSION")
        );
        let stderr = String::from_utf8(output.stderr).unwrap();
        let file = fs::read_to_string(log).unwrap();
        for text in [&stderr, &file] {
            assert!(text.lines().next().unwrap().ends_with(&expected), "{text}");
            assert_eq!(text.matches("event=command_start ").count(), 1);
            assert!(!text.contains("event=version_mismatch"));
        }
    }
}

#[test]
fn debug_builds_log_by_default_and_release_builds_do_not() {
    let root = tempfile::tempdir().unwrap();
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(POST).path("/file/search");
        then.json_body(json!({"success":true,"data":{"totalCount":0,"items":[]}}));
    });
    let output = command(root.path(), server.base_url())
        .args(["ls", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    list.assert_calls(1);
    assert!(output.stderr.is_empty());
    serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap();
    let logs = root.path().join("logs");
    if cfg!(debug_assertions) {
        let files: Vec<_> = fs::read_dir(logs).unwrap().collect();
        assert_eq!(files.len(), 1);
        let path = files[0].as_ref().unwrap().path();
        assert_eq!(path.extension().unwrap(), "log");
        let log = fs::read_to_string(path).unwrap();
        assert!(log.contains("endpoint=/file/search status=200"));
        assert!(!log.contains(AUTHORIZATION));
    } else {
        assert!(!logs.exists());
    }
}

#[test]
fn directory_logs_are_unique_and_replace_the_debug_default() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("custom/traces");
    for target in ["custom/traces/", "custom/traces"] {
        let output = Command::new(env!("CARGO_BIN_EXE_cloud139"))
            .current_dir(root.path())
            .args(["--config", "missing.toml", "ls", "--log-file", target])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
    }
    assert!(!root.path().join("logs").exists());
    let files: Vec<_> = fs::read_dir(dir).unwrap().collect();
    assert_eq!(files.len(), 2);
    for file in files {
        let path = file.unwrap().path();
        assert_eq!(path.extension().unwrap(), "log");
        assert!(fs::read_to_string(&path).unwrap().contains("exit_code=1"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(path.metadata().unwrap().mode() & 0o077, 0);
        }
    }
}

#[test]
fn implicit_logging_cannot_create_a_source_or_block_commands() {
    let root = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cloud139"))
            .current_dir(root.path())
            .args(["--config", "missing.toml"])
            .args(args)
            .output()
            .unwrap()
    };
    for args in [["upload", "logs"], ["upload", "."]] {
        let output = run(&args);
        assert!(!String::from_utf8_lossy(&output.stderr).contains("日志"));
        assert!(!root.path().join("logs").exists());
    }
    let original = run(&["ls", "--log-file", "trace"]);
    assert!(root.path().join("trace").is_file());
    fs::write(root.path().join("logs"), "已有文件").unwrap();
    let output = run(&["ls"]);
    assert_eq!(output.status.code(), original.status.code());
    assert_eq!(output.stderr, original.stderr);
    assert_eq!(
        fs::read_to_string(root.path().join("logs")).unwrap(),
        "已有文件"
    );
}

#[test]
fn sync_log_file_counts_pages_and_keeps_stdout_json() {
    let root = tempfile::tempdir().unwrap();
    let server = MockServer::start();
    let first = server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .json_body_includes(json!({"pageInfo":{"pageCursor":""}}).to_string());
        then.json_body(json!({"success":true,"data":{"items":[],"nextPageCursor":"second"}}));
    });
    let second = server.mock(|when, then| {
        when.method(POST)
            .path("/file/list")
            .json_body_includes(json!({"pageInfo":{"pageCursor":"second"}}).to_string());
        then.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    fs::create_dir(root.path().join("source")).unwrap();
    let output = command(root.path(), server.base_url())
        .args([
            "sync",
            "source",
            "cloud:/",
            "--verify",
            "--format",
            "json",
            "--log-file",
            "requests.log",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1);
    let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(report["failures"], json!([]));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("event=sync_phase_start"));
    first.assert_calls(1);
    second.assert_calls(1);

    let log = fs::read_to_string(root.path().join("requests.log")).unwrap();
    let starts: Vec<_> = log
        .lines()
        .filter(|line| line.contains("event=http_request_start"))
        .collect();
    let ends: Vec<_> = log
        .lines()
        .filter(|line| line.contains("event=http_request_end"))
        .collect();
    assert_eq!(starts.len(), 2);
    assert_eq!(ends.len(), starts.len());
    for (start, end) in starts.into_iter().zip(ends) {
        assert!(start.contains("method=POST endpoint=/file/list"));
        assert!(end.contains(field(start, "request_id=")));
        assert!(end.contains("status=200"));
        assert!(end.contains("outcome=ok"));
        let elapsed = field(end, "elapsed_ms=").trim_start_matches("elapsed_ms=");
        assert!(elapsed.parse::<f64>().unwrap() >= 0.0);
    }
    let (_, execute) = log
        .split_once("event=sync_phase_start phase=execute")
        .unwrap();
    assert!(!execute.contains("event=http_request_start"));
    assert!(execute.contains("event=sync_phase_end phase=execute ok=true"));
    assert!(!log.contains('\x1b'));
    assert!(!log.contains(AUTHORIZATION));
    assert!(!log.contains(REFRESH_TOKEN));
}

fn field<'a>(line: &'a str, prefix: &str) -> &'a str {
    line.split_whitespace()
        .find(|key| key.starts_with(prefix))
        .unwrap()
}

#[test]
fn http_429_is_logged_and_flushed_on_error_exit() {
    let root = tempfile::tempdir().unwrap();
    let server = MockServer::start();
    let limited = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.status(429).header("Retry-After", "1");
    });
    fs::create_dir(root.path().join("source")).unwrap();
    let output = command(root.path(), server.base_url())
        .args([
            "--log-file",
            "error.log",
            "sync",
            "source",
            "cloud:/",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    limited.assert_calls(1);
    let log = fs::read_to_string(root.path().join("error.log")).unwrap();
    assert_eq!(log.matches("event=http_request_start").count(), 1);
    assert_eq!(log.matches("event=http_request_end").count(), 1);
    assert!(log.contains("endpoint=/file/list status=429"));
    assert!(log.contains("outcome=http_error"));
    assert!(log.contains("exit_code=1"));
    assert!(log.contains("error 操作失败"));
}

#[test]
fn get_url_prints_only_the_signed_link_without_transferring_or_logging_it() {
    let root = tempfile::tempdir().unwrap();
    let server = MockServer::start();
    let url = server.url(format!("/payload?sign={SIGNATURE}&name=a%20b"));
    server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"item","name":"movie.bin","type":"file"},
            {"fileId":"dir","name":"docs","type":"folder"}
        ]}}));
    });
    let link = server.mock(|when, then| {
        when.method(POST)
            .path("/file/getDownloadUrl")
            .json_body(json!({"fileId":"item"}));
        then.json_body(json!({"success":true,"data":{
            "cdnUrl":url,"url":server.url("/fallback")
        }}));
    });
    let unexpected = server.mock(|when, then| {
        when.any_request();
        then.status(403);
    });
    let result = json!({"status":"url_resolved","url":url});
    for format in ["text", "json", "ndjson"] {
        let log = format!("{format}.log");
        let mut cmd = command(root.path(), server.base_url());
        cmd.args(["--log-file", &log, "download", "--get-url", "/movie.bin"]);
        if format != "text" {
            cmd.args(["--format", format]);
        }
        let output = cmd.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        if format == "text" {
            assert_eq!(stdout, format!("{url}\n"));
        } else {
            let records: Vec<serde_json::Value> = stdout
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            if format == "json" {
                assert_eq!(records, std::slice::from_ref(&result));
            } else {
                assert_eq!(records.len(), 3);
                assert_eq!(records[0]["event"], "command_started");
                assert_eq!(records[1]["event"], "result");
                assert_eq!(records[1]["result"], result);
                assert_eq!(records[2]["event"], "command_finished");
                assert_eq!(records[2]["exit_code"], 0);
            }
        }
        assert!(!root.path().join("movie.bin").exists());
        let log = fs::read_to_string(root.path().join(log)).unwrap();
        assert!(!log.contains(SIGNATURE));
        assert!(!log.contains("cdn_download"));
    }
    let output = command(root.path(), server.base_url())
        .args(["download", "--get-url", "/docs"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("不是文件") && !stderr.contains("--recursive"),
        "{stderr}"
    );
    link.assert_calls(3);
    unexpected.assert_calls(0);
}

#[test]
fn download_logs_the_cdn_request_without_the_signed_link() {
    let root = tempfile::tempdir().unwrap();
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"item","name":"movie.bin","type":"file","size":4}
        ]}}));
    });
    let link = server.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.json_body(json!({"success":true,"data":{
            "url":server.url(format!("/payload?sign={SIGNATURE}"))
        }}));
    });
    let download = server.mock(|when, then| {
        when.method(GET)
            .path("/payload")
            .query_param("sign", SIGNATURE);
        then.status(403);
    });
    let output = command(root.path(), server.base_url())
        .args(["--log-file", "download.log", "download", "/movie.bin"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    list.assert_calls(1);
    link.assert_calls(1);
    download.assert_calls(1);
    let log = fs::read_to_string(root.path().join("download.log")).unwrap();
    assert!(log.contains("method=GET endpoint=cdn_download status=403"));
    assert!(!log.contains(SIGNATURE));
    assert!(!String::from_utf8_lossy(&output.stderr).contains(SIGNATURE));
}

#[test]
fn log_file_omits_untrusted_api_error_details() {
    let root = tempfile::tempdir().unwrap();
    let server = MockServer::start();
    let rejected = server.mock(|when, then| {
        when.method(POST).path("/file/search");
        then.json_body(json!({"success":false,"message":format!(
            "Authorization: {AUTHORIZATION} Cookie: {REFRESH_TOKEN} https://cdn.invalid/?sign={SIGNATURE}"
        )}));
    });
    let output = command(root.path(), server.base_url())
        .args(["--log-file", "rejected.log", "ls"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    rejected.assert_calls(1);
    let log = fs::read_to_string(root.path().join("rejected.log")).unwrap();
    assert!(log.contains("endpoint=/file/search status=200"));
    assert!(log.contains("error 操作失败"));
    for secret in [AUTHORIZATION, REFRESH_TOKEN, SIGNATURE] {
        assert!(!log.contains(secret));
    }
}

#[test]
fn log_path_conflicts_are_rejected_before_requests() {
    let root = tempfile::tempdir().unwrap();
    let server = MockServer::start();
    let unexpected = server.mock(|when, then| {
        when.path("/file/list");
        then.status(500);
    });
    fs::create_dir(root.path().join("source")).unwrap();
    let existing = root.path().join("existing.log");
    fs::write(&existing, "已有内容").unwrap();
    for (args, expected) in [
        (
            &["--log-file", "existing.log", "ls"][..],
            "无法新建日志文件",
        ),
        (
            &["--log-file", "report.json", "ls", "-o", "./report.json"][..],
            "列表输出文件冲突",
        ),
        (
            &["--log-file", "source", "upload", "source"][..],
            "上传源冲突",
        ),
        (
            &["--log-file", "report.json/", "ls", "-o", "report.json"][..],
            "列表输出文件冲突",
        ),
        (
            &["--log-file", "source/trace.log", "upload", "./source"][..],
            "上传源冲突",
        ),
        (
            &[
                "--log-file",
                "source/trace.log",
                "sync",
                "source",
                "cloud:/",
            ][..],
            "同步源冲突",
        ),
        (
            &["--log-file", "movie.bin", "download", "/movie.bin"][..],
            "下载目标冲突",
        ),
    ] {
        let output = command(root.path(), server.base_url())
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{output:?}"
        );
    }
    let output = Command::new(env!("CARGO_BIN_EXE_cloud139"))
        .current_dir(root.path())
        .args([
            "--config",
            "future.toml",
            "--log-file",
            "./future.toml",
            "ls",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("配置文件冲突"));
    assert!(!root.path().join("future.toml").exists());
    assert!(!root.path().join("report.json").exists());
    assert!(!root.path().join("source/trace.log").exists());
    assert_eq!(fs::read_dir(root.path().join("source")).unwrap().count(), 0);
    assert!(!root.path().join("movie.bin").exists());
    assert_eq!(fs::read_to_string(existing).unwrap(), "已有内容");
    unexpected.assert_calls(0);
}

#[test]
fn log_path_conflicts_respect_case_insensitive_file_systems() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("case-probe"), "").unwrap();
    if !root.path().join("CASE-PROBE").exists() {
        return;
    }
    fs::create_dir(root.path().join("source")).unwrap();
    for (args, label, candidate) in [
        (
            &["--log-file", "REPORT.JSON", "ls", "-o", "report.json"][..],
            "列表输出文件",
            "REPORT.JSON",
        ),
        (
            &["--log-file", "SOURCE/log", "upload", "source"][..],
            "上传源",
            "source/log",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_cloud139"))
            .current_dir(root.path())
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(label),
            "{output:?}"
        );
        assert!(!root.path().join(candidate).exists());
    }
}
