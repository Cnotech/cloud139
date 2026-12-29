//! 覆盖 CLI 结构化结果、实时进度和调用方超时。
use super::{Server, file, folder, verified_file};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn ndjson_events(output: std::process::Output, command: &str, code: i32) -> Vec<Value> {
    assert_eq!(output.status.code(), Some(code), "{:?}", output);
    let events: Vec<Value> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .split_inclusive('\n')
        .map(|line| ndjson_record(line, command))
        .collect();
    assert_eq!(
        events
            .iter()
            .filter(|event| event["event"] == "command_started")
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event["event"] == "command_finished")
            .count(),
        1
    );
    assert_eq!(events[0]["event"], "command_started");
    assert_eq!(events.last().unwrap()["event"], "command_finished");
    assert_eq!(events.last().unwrap()["exit_code"], code);
    events
}

fn ndjson_record(line: &str, command: &str) -> Value {
    let record = line.strip_suffix('\n').expect("NDJSON 事件必须以换行结尾");
    let event: Value =
        serde_json::from_str(record).unwrap_or_else(|_| panic!("无效 NDJSON：{line}"));
    assert_eq!(event["schema_version"], 1);
    assert_eq!(event["command"], command);
    assert!(event["event"].is_string(), "{event:#}");
    event
}

#[test]
fn ndjson_lists_files_and_empty_directories() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    server.set(
        "/",
        vec![folder("empty-id", "empty"), file("data-id", "data.bin")],
    );
    let events = ndjson_events(
        server
            .cli(temp.path())
            .args(["ls", "-R", "/", "--format", "ndjson"])
            .output()
            .unwrap(),
        "ls",
        0,
    );
    assert!(events.iter().any(|event| event["event"] == "list_directory"
        && event["path"] == "/empty"
        && event["total"] == 0));
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "list_entry" && event["entry"]["name"] == "data.bin")
    );
}

#[test]
fn ndjson_reports_each_file_in_directory_transfers() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    server.state.lock().unwrap().multipart_content = Some(b"data");
    let source = temp.path().join("source");
    std::fs::create_dir(&source).unwrap();
    for name in ["short.txt", "second.txt"] {
        std::fs::write(source.join(name), b"data").unwrap();
    }
    let upload = ndjson_events(
        server
            .cli(temp.path())
            .args(["--format", "ndjson", "upload"])
            .arg(&source)
            .output()
            .unwrap(),
        "upload",
        0,
    );

    server.set("/", vec![folder("folder-id", "downloads")]);
    server.set(
        "folder-id",
        vec![file("file-1", "short.txt"), file("file-2", "second.txt")],
    );
    let destination = temp.path().join("destination");
    let download = ndjson_events(
        server
            .cli(temp.path())
            .args(["download", "-r", "/downloads"])
            .arg(&destination)
            .args(["--format", "ndjson"])
            .output()
            .unwrap(),
        "download",
        0,
    );
    for (events, directory, confirmed) in [(&upload, "", 4), (&download, "/downloads/", 0)] {
        let started: Vec<_> = events
            .iter()
            .filter(|e| e["event"] == "transfer_started")
            .collect();
        assert_eq!(started.len(), 2);
        assert_ne!(started[0]["transfer_id"], started[1]["transfer_id"]);
        for name in ["short.txt", "second.txt"] {
            let path = format!("{directory}{name}");
            let transfer: Vec<_> = events.iter().filter(|e| e["path"] == path).collect();
            assert_eq!(transfer.first().unwrap()["event"], "transfer_started");
            assert_eq!(transfer.last().unwrap()["event"], "transfer_finished");
            assert!(transfer.iter().any(|e| e["event"] == "transfer_progress"));
            assert!(
                transfer
                    .iter()
                    .all(|e| e["attempt"] == 1 && e["transfer_id"] == transfer[0]["transfer_id"])
            );
            let finish = transfer.last().unwrap();
            assert_eq!(finish["status"], "success");
            assert_eq!(finish["bytes_processed"], 4);
            assert_eq!(finish["bytes_confirmed"], confirmed);
            assert_eq!(finish["total_bytes"], 4);
            assert_eq!(std::fs::read(destination.join(name)).unwrap(), b"data");
        }
        assert_eq!(
            events[events.len() - 2]["result"],
            json!({"status": "completed"})
        );
    }
}

#[test]
fn ndjson_sync_limits_active_transfers_to_jobs() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    server.set(
        "/",
        (0..10)
            .map(|n| file(&format!("id-{n}"), &format!("{n}.bin")))
            .collect(),
    );
    for jobs in [2, 8] {
        let destination = temp.path().join(format!("jobs-{jobs}"));
        let events = ndjson_events(
            server
                .cli(temp.path())
                .args(["sync", "--format", "ndjson", "-j"])
                .arg(jobs.to_string())
                .arg("cloud:/")
                .arg(&destination)
                .output()
                .unwrap(),
            "sync",
            0,
        );
        let mut active = std::collections::HashSet::new();
        let mut peak = 0;
        for event in events {
            match event["event"].as_str().unwrap() {
                "transfer_started" => {
                    assert!(active.insert(event["transfer_id"].as_u64().unwrap()));
                    peak = peak.max(active.len());
                }
                "transfer_finished" => {
                    assert_eq!(event["status"], "success");
                    assert!(active.remove(&event["transfer_id"].as_u64().unwrap()));
                }
                "result" => assert_eq!(event["result"]["downloaded"], 10),
                _ => {}
            }
        }
        assert!(active.is_empty());
        assert_eq!(peak, jobs);
        for n in 0..10 {
            assert_eq!(
                std::fs::read(destination.join(format!("{n}.bin"))).unwrap(),
                b"data"
            );
        }
    }
}

#[test]
fn ndjson_reports_sync_preview_execution_and_command_errors() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let events = ndjson_events(
        server
            .sync_command(temp.path())
            .args(["-n", "--format", "ndjson"])
            .output()
            .unwrap(),
        "sync",
        0,
    );
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "sync_plan" && event["action"] == "upload")
    );
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "result" && event["result"]["dryRun"] == true)
    );
    assert!(
        !events
            .iter()
            .any(|event| event["event"] == "transfer_started")
    );
    assert!(server.mutations().is_empty());

    {
        let mut state = server.state.lock().unwrap();
        state.multipart_content = Some(b"new content");
        state.sync_mutations = true;
    }
    let changes = ndjson_events(
        server
            .sync_command(temp.path())
            .args(["--format", "ndjson"])
            .output()
            .unwrap(),
        "sync",
        0,
    );
    let finished = changes
        .iter()
        .find(|event| event["event"] == "transfer_finished")
        .unwrap();
    assert_eq!(finished["path"], "movie.bin");
    assert_eq!(finished["bytes_processed"], 11);
    assert_eq!(finished["bytes_confirmed"], 11);
    assert_eq!(finished["status"], "success");
    assert!(!changes.iter().any(|event| event["event"] == "sync_plan"));
    assert_eq!(
        changes[changes.len() - 2]["result"]["changes"],
        json!([{"path": "movie.bin", "action": "upload"}])
    );

    let outcome = server
        .cli(temp.path())
        .args(["--format", "ndjson", "rm", "/"])
        .output()
        .unwrap();
    assert!(!outcome.stderr.is_empty());
    let events = ndjson_events(outcome, "rm", 1);
    assert_eq!(events.last().unwrap()["error_code"], "command_failed");
}

#[test]
fn structured_formats_cover_mutation_results_and_login_failure() {
    for format in ["json", "ndjson"] {
        let server = Server::new();
        let temp = tempfile::tempdir().unwrap();
        server.set(
            "/",
            vec![folder("target-id", "target"), file("source-id", "source")],
        );
        for (args, expected) in [
            (
                &["cp", "/source", "/target"][..],
                json!({"status": "completed", "target": "/target"}),
            ),
            (
                &["mv", "/source", "/target"],
                json!({"status": "completed", "target": "/target"}),
            ),
            (
                &["mkdir", "/new"],
                json!({"status": "directory_ready", "path": "/new"}),
            ),
            (
                &["mkdir", "-p", "/target"],
                json!({"status": "directory_ready", "path": "/target"}),
            ),
            (
                &["rename", "/source", "renamed"],
                json!({"status": "renamed", "name": "renamed"}),
            ),
            (
                &["rm", "/source"],
                json!({"status": "cancelled", "path": "/source"}),
            ),
            (
                &["rm", "/source", "--yes"],
                json!({"status": "trashed", "path": "/source"}),
            ),
        ] {
            let output = server
                .cli(temp.path())
                .args(args)
                .args(["--format", format])
                .output()
                .unwrap();
            if format == "json" {
                assert_eq!(json_result(output), expected, "{args:?}");
            } else {
                let events = ndjson_events(output, args[0], 0);
                assert_eq!(events.len(), 3);
                assert_eq!(events[1]["event"], "result");
                assert_eq!(events[1]["result"], expected, "{args:?}");
            }
        }
        let token = "!invalid-test-token!";
        let mut command = server.cli(temp.path());
        let profile = temp.path().join("profile.toml");
        let original = std::fs::read(&profile).unwrap();
        let output = command
            .args(["login", "--token", token, "--format", format])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(!output.stderr.is_empty());
        assert!(!String::from_utf8_lossy(&output.stderr).contains(token));
        assert!(!String::from_utf8_lossy(&output.stdout).contains(token));
        assert_eq!(std::fs::read(&profile).unwrap(), original);
        if format == "json" {
            assert!(output.stdout.is_empty());
        } else {
            let events = ndjson_events(output, "login", 1);
            assert_eq!(events.len(), 2);
            assert_eq!(events[1]["error_code"], "command_failed");
        }
    }
}

fn json_result(output: std::process::Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.ends_with('\n'));
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    serde_json::from_str(&stdout).unwrap()
}

#[test]
fn json_transfer_commands_emit_one_result_and_preserve_contents() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    server.state.lock().unwrap().multipart_content = Some(b"data");
    std::fs::write(temp.path().join("文件.txt"), b"data").unwrap();
    let upload = server
        .cli(temp.path())
        .args(["--format", "json", "upload", "文件.txt"])
        .output()
        .unwrap();
    assert_eq!(json_result(upload), json!({"status": "completed"}));
    let download = server
        .cli(temp.path())
        .args([
            "download",
            "/文件.txt",
            "downloaded.txt",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(download.stderr.is_empty());
    assert_eq!(json_result(download), json!({"status": "completed"}));
    assert_eq!(
        std::fs::read(temp.path().join("downloaded.txt")).unwrap(),
        b"data"
    );
}

#[test]
fn ndjson_does_not_report_transfers_when_verify_skips() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    server.set(
        "/",
        vec![verified_file(
            "existing-id",
            "movie.bin",
            b"new content",
            true,
        )],
    );
    let events = ndjson_events(
        server
            .sync_command(temp.path())
            .args(["--verify", "--format", "ndjson"])
            .output()
            .unwrap(),
        "sync",
        0,
    );
    assert!(
        events
            .iter()
            .any(|e| e["event"] == "result" && e["result"]["skipped"] == 1),
        "{events:#?}"
    );
    assert!(
        !server
            .mutations()
            .iter()
            .any(|(endpoint, _)| endpoint == "/file/create")
    );
    let transfers: Vec<_> = events
        .iter()
        .filter(|event| {
            event["event"]
                .as_str()
                .is_some_and(|name| name.starts_with("transfer_"))
        })
        .collect();
    assert!(transfers.is_empty(), "{transfers:#?}");
}

#[test]
fn ndjson_distinguishes_retried_and_failed_downloads_in_sync() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    server.set(
        "/",
        vec![file("retry-id", "retry.bin"), file("fail-id", "fail.bin")],
    );
    {
        let mut state = server.state.lock().unwrap();
        state.disconnect_payload_once = true;
        state.fail_download = Some("fail-id".into());
    }
    let destination = temp.path().join("destination");
    std::fs::create_dir(&destination).unwrap();
    std::fs::write(destination.join("extra.bin"), b"keep").unwrap();
    let output = server
        .cli(temp.path())
        .args([
            "--format",
            "ndjson",
            "sync",
            "cloud:/",
            "destination",
            "--delete",
        ])
        .output()
        .unwrap();
    assert!(!output.stderr.is_empty());
    let events = ndjson_events(output, "sync", 1);
    assert_eq!(
        events
            .iter()
            .filter(|event| event["event"] == "result")
            .count(),
        1
    );

    let retried: Vec<_> = events.iter().filter(|e| e["path"] == "retry.bin").collect();
    let names: Vec<_> = retried
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "transfer_started",
            "transfer_progress",
            "transfer_restarted",
            "transfer_progress",
            "transfer_finished"
        ],
        "{retried:#?}"
    );
    assert!(
        retried
            .iter()
            .all(|e| e["transfer_id"] == retried[0]["transfer_id"])
    );
    assert_eq!(retried[1]["bytes_processed"], 2);
    assert_eq!(retried[1]["attempt"], 1);
    let restarted = retried[2];
    assert_eq!(restarted["attempt"], 2);
    assert_eq!(restarted["bytes_processed"], 0);
    assert_eq!(restarted["bytes_confirmed"], 0);
    assert_eq!(restarted["elapsed_ms"], 0);
    assert_eq!(restarted["average_bytes_per_sec"], Value::Null);
    assert_eq!(retried[3]["attempt"], 2);
    assert_eq!(retried[4]["attempt"], 2);
    assert_eq!(retried[4]["status"], "success");
    assert_eq!(retried[4]["bytes_processed"], 4);
    assert_eq!(
        std::fs::read(destination.join("retry.bin")).unwrap(),
        b"data"
    );

    let failed: Vec<_> = events.iter().filter(|e| e["path"] == "fail.bin").collect();
    assert_eq!(failed.len(), 2);
    assert_eq!(failed[0]["event"], "transfer_started");
    assert_ne!(failed[0]["transfer_id"], retried[0]["transfer_id"]);
    assert_eq!(failed[1]["event"], "transfer_finished");
    assert_eq!(failed[1]["transfer_id"], failed[0]["transfer_id"]);
    assert_eq!(failed[1]["status"], "failed");
    assert_eq!(failed[1]["attempt"], 1);
    assert!(!destination.join("fail.bin").exists());
    assert_eq!(
        std::fs::read(destination.join("extra.bin")).unwrap(),
        b"keep"
    );

    assert_eq!(events[events.len() - 2]["event"], "result");
    let report = &events[events.len() - 2]["result"];
    assert_eq!(
        report["changes"],
        json!([{"path": "retry.bin", "action": "download"}])
    );
    assert_eq!(report["failures"][0]["path"], "fail.bin");
    assert_eq!(report["deleted"], 0);
    assert_eq!(events.last().unwrap()["error_code"], "command_failed");
    let state = server.state.lock().unwrap();
    assert_eq!(
        state
            .requests
            .iter()
            .filter(|(path, _)| path == "/payload")
            .count(),
        2
    );
    assert_eq!(
        state
            .requests
            .iter()
            .filter(|(path, body)| path == "/file/getDownloadUrl" && body["fileId"] == "fail-id")
            .count(),
        1
    );
}

#[test]
fn ndjson_reports_rapid_upload_and_unknown_download_size() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("source.txt"), b"data").unwrap();
    let events = ndjson_events(
        server
            .cli(temp.path())
            .args(["upload", "source.txt", "--format", "ndjson"])
            .output()
            .unwrap(),
        "upload",
        0,
    );
    let finish = events
        .iter()
        .find(|e| e["event"] == "transfer_finished")
        .unwrap();
    assert_eq!(finish["total_bytes"], 4);
    assert_eq!(finish["bytes_processed"], 0);
    assert_eq!(finish["bytes_confirmed"], 0);
    assert_eq!(finish["elapsed_ms"], 0);
    assert_eq!(finish["average_bytes_per_sec"], Value::Null);
    assert_eq!(finish["status"], "success");
    assert!(
        !server
            .mutations()
            .iter()
            .any(|(path, _)| path.starts_with("/part/") || path == "/file/complete")
    );

    server.set(
        "/",
        vec![json!({"fileId": "unknown", "name": "unknown.txt", "type": "file"})],
    );
    server.state.lock().unwrap().close_delimited_payload = Some(b"data");
    let events = ndjson_events(
        server
            .cli(temp.path())
            .args([
                "download",
                "/unknown.txt",
                "downloaded.txt",
                "--format",
                "ndjson",
            ])
            .output()
            .unwrap(),
        "download",
        0,
    );
    let finish = events
        .iter()
        .find(|e| e["event"] == "transfer_finished")
        .unwrap();
    assert!(finish.get("total_bytes").is_some_and(Value::is_null));
    assert_eq!(finish["bytes_processed"], 4);
    assert_eq!(finish["status"], "success");
    assert_eq!(
        std::fs::read(temp.path().join("downloaded.txt")).unwrap(),
        b"data"
    );
}

const STALLED_UPLOAD_DATA: &[u8] = &[b'a'; 64 * 1024];

fn stalled_upload(server: &Server, root: &std::path::Path) -> std::process::Command {
    {
        let mut state = server.state.lock().unwrap();
        state.multipart_content = Some(STALLED_UPLOAD_DATA);
        state.stall_upload_reply = true;
    }
    std::fs::write(root.join("stalled.txt"), STALLED_UPLOAD_DATA).unwrap();
    let mut command = server.cli(root);
    command.args([
        "upload",
        "stalled.txt",
        "--format",
        "ndjson",
        "--log-file",
        "upload.log",
    ]);
    command
}

struct RunningCli(Child);

impl Drop for RunningCli {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn ndjson_flushes_upload_progress_before_caller_timeout() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let mut child = RunningCli(
        stalled_upload(&server, temp.path())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = child.0.stdout.take().unwrap();
    let (send, events) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || send.send(line).is_err() {
                break;
            }
        }
    });

    let first = events.recv_timeout(Duration::from_secs(8)).unwrap();
    assert_eq!(ndjson_record(&first, "upload")["event"], "command_started");
    let second = events.recv_timeout(Duration::from_secs(8)).unwrap();
    let transfer = ndjson_record(&second, "upload");
    assert_eq!(transfer["event"], "transfer_started");
    assert_eq!(transfer["average_bytes_per_sec"], Value::Null);
    let deadline = Instant::now() + Duration::from_secs(8);
    let size = STALLED_UPLOAD_DATA.len() as u64;
    let progress = loop {
        let line = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        let event = ndjson_record(&line, "upload");
        assert_eq!(event["event"], "transfer_progress");
        if event["bytes_processed"] == size {
            break event;
        }
    };
    assert!(started.elapsed() >= Duration::from_millis(900));
    assert_eq!(progress["transfer_id"], transfer["transfer_id"]);
    assert_eq!(progress["path"], "stalled.txt");
    assert_eq!(progress["attempt"], 1);
    assert_eq!(progress["bytes_confirmed"], 0);
    assert_eq!(progress["total_bytes"], size);
    let elapsed = progress["elapsed_ms"].as_u64().unwrap();
    assert!(elapsed > 0);
    let speed = progress["average_bytes_per_sec"].as_u64().unwrap();
    let scaled_bytes = size * 1_000;
    // 平均速度使用完整耗时，elapsed_ms 向下取整。
    let expected = scaled_bytes / (elapsed + 1)..=scaled_bytes / elapsed;
    assert!(expected.contains(&speed), "{progress:#}");
    assert_eq!(
        events.recv_timeout(Duration::from_millis(1_250)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );

    child.0.kill().unwrap();
    assert!(!child.0.wait().unwrap().success());
    reader.join().unwrap();
    assert!(events.try_iter().next().is_none());
    assert!(
        !server
            .mutations()
            .iter()
            .any(|(path, _)| path == "/file/complete")
    );
}

#[test]
fn ndjson_reports_upload_idle_timeout_with_last_progress() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let output = stalled_upload(&server, temp.path()).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("分片 1 上传超时"));
    assert!(
        stderr
            .contains("phase=awaiting_response idle_seconds=90 body_bytes=65536 part_bytes=65536")
    );
    let events = ndjson_events(output, "upload", 1);
    let finish = &events[events.len() - 2];
    assert_eq!(finish["event"], "transfer_finished");
    assert_eq!(finish["status"], "failed");
    let size = STALLED_UPLOAD_DATA.len() as u64;
    assert_eq!(finish["bytes_processed"], size);
    assert_eq!(finish["bytes_confirmed"], 0);
    assert_eq!(finish["total_bytes"], size);
    assert!(finish["elapsed_ms"].as_u64().unwrap() >= 90_000);
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "transfer_progress"
                && event["transfer_id"] == finish["transfer_id"]
                && event["bytes_processed"] == size)
    );
    assert_eq!(events.last().unwrap()["error_code"], "timeout");
    assert!(
        !server
            .mutations()
            .iter()
            .any(|(path, _)| path == "/file/complete")
    );
    let log = std::fs::read_to_string(temp.path().join("upload.log")).unwrap();
    assert!(log.lines().any(|line| {
        line.contains(
            "event=upload_part_body_ready part_number=1 body_bytes=65536 part_bytes=65536",
        )
    }));
    assert!(log.lines().any(|line| line.contains(
        "event=upload_part_idle_timeout part_number=1 phase=awaiting_response idle_seconds=90 body_bytes=65536 part_bytes=65536"
    )));
    assert!(
        log.lines()
            .any(|line| line.contains("endpoint=cdn_upload_part")
                && line.contains("outcome=timeout"))
    );
}

#[test]
fn empty_directory_transfers_only_report_the_destination() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    server.set("/", vec![folder("id", "empty")]);
    server.set("id", vec![]);
    std::fs::create_dir(root.join("src")).unwrap();
    for (args, expected) in [
        (&["upload", "src/", "/empty"][..], "上传完成  /empty"),
        (&["download", "-r", "/empty", "out"][..], "下载完成  out"),
    ] {
        let output = server.cli(root).args(args).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim_end(),
            expected
        );
        assert!(output.stderr.is_empty());
    }
    assert!(root.join("out").is_dir());
}

#[test]
fn text_transfers_report_actual_destinations_and_no_terminal_markup() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    server.state.lock().unwrap().assigned_upload_name = Some(("note.txt", "note (1).txt"));
    std::fs::write(root.join("note.txt"), b"data").unwrap();
    let upload = server
        .cli(root)
        .args(["upload", "note.txt"])
        .output()
        .unwrap();
    assert!(upload.status.success(), "{upload:?}");
    let text = String::from_utf8(upload.stdout).unwrap();
    assert!(
        text.starts_with("上传完成  /note (1).txt  ·  4 B  ·  "),
        "{text}"
    );
    assert_eq!(text.lines().count(), 1);
    assert!(upload.stderr.is_empty());
    server.set("/", vec![folder("id", "目录")]);
    server.set("id", vec![file("first", "a"), file("second", "b")]);
    std::fs::create_dir(root.join("out")).unwrap();
    let download = server
        .cli(root)
        .args(["download", "-r", "/目录", "out"])
        .output()
        .unwrap();
    assert!(download.status.success(), "{download:?}");
    let text = String::from_utf8(download.stdout).unwrap();
    let destination = std::path::Path::new("out").join("目录");
    assert!(
        text.starts_with(&format!(
            "下载完成  {}  ·  2 个文件  ·  8 B",
            destination.display()
        )),
        "{text}"
    );
    assert_eq!(text.lines().count(), 1);
    assert!(download.stderr.is_empty());
    let missing = server
        .cli(root)
        .args(["upload", "missing.txt"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    assert!(missing.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&missing.stderr),
        "错误  本地源路径 missing.txt 不存在\n"
    );
}

#[test]
fn upload_uses_target_name_or_preserves_source_in_an_existing_directory() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::write(root.join("local.img.gz"), b"data").unwrap();
    for (dest, parent, name, saved) in [
        ("/test.img.gz", "/", "test.img.gz", "/test.img.gz"),
        ("backup/新 名称", "dir", "新 名称", "/backup/新 名称"),
        ("/backup", "dir", "local.img.gz", "/backup/local.img.gz"),
        ("/backup/", "dir", "local.img.gz", "/backup/local.img.gz"),
        ("/v1.2", "version", "local.img.gz", "/v1.2/local.img.gz"),
    ] {
        let server = Server::new();
        // 已有目录可能出现在下一页，不能在第一页未命中时直接创建同名文件。
        server.state.lock().unwrap().page_size = 1;
        server.set(
            "/",
            vec![folder("dir", "backup"), folder("version", "v1.2")],
        );
        let output = server
            .cli(root)
            .args(["upload", "local.img.gz", dest])
            .output()
            .unwrap();
        assert!(output.status.success(), "{dest}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(saved),
            "{output:?}"
        );
        let writes = server.mutations();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].0, "/file/create");
        assert_eq!(writes[0].1["parentFileId"], parent);
        assert_eq!(writes[0].1["name"], name);
    }
}

#[test]
fn upload_named_file_respects_conflicts_and_reports_actual_receipt() {
    let server = Server::new();
    server.set("/", vec![folder("dir", "backup")]);
    server.set("dir", vec![file("original", "target.txt")]);
    server.state.lock().unwrap().assigned_upload_name = Some(("target.txt", "target (1).txt"));
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::write(root.join("source.txt"), b"data").unwrap();
    for (dest, reason) in [
        ("/backup/target.txt", "--force"),
        ("/backup/target.txt/", "远程路径 /backup/target.txt 是文件"),
        (
            "/backup/target.txt/sub",
            "远程路径 /backup/target.txt 是文件",
        ),
        ("/missing/target.txt", "远程目标目录 /missing 不存在"),
        ("/missing/.", "远程目标目录 /missing 不存在"),
    ] {
        let output = server
            .cli(root)
            .args(["upload", "source.txt", dest])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{dest}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(reason),
            "{dest}: {output:?}"
        );
    }
    assert!(server.mutations().is_empty());
    let output = server
        .cli(root)
        .args(["upload", "-f", "source.txt", "/backup/target.txt"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("/backup/target (1).txt"));
    let writes = server.mutations();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, "/file/create");
    assert_eq!(writes[0].1["name"], "target.txt");
}

#[test]
fn upload_missing_remote_directory_identifies_destination_without_writing() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::write(root.join("local.img.gz"), b"data").unwrap();
    let output = server
        .cli(root)
        .args(["upload", "local.img.gz", "/test.img.gz/"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("远程目标目录 /test.img.gz 不存在"),
        "{error}"
    );
    assert!(error.contains("cloud139 mkdir -p") && !error.contains("local.img.gz"));
    assert!(server.mutations().is_empty());
}

#[test]
fn text_preview_names_deletion_target_on_both_sides() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("here")).unwrap();
    std::fs::write(root.join("here/local.txt"), b"data").unwrap();
    server.set("/", vec![file("first", "remote.txt")]);
    for (src, dest, expected) in [
        ("here", "cloud:/", "删除云端  remote.txt"),
        ("cloud:/", "here", "删除本地  local.txt"),
    ] {
        let output = server
            .cli(root)
            .args(["sync", "-n", "--delete", src, dest])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            text.contains(expected) && text.contains("未执行更改"),
            "{text}"
        );
        assert!(!text.contains('\x1b') && output.stderr.is_empty());
    }
    assert!(root.join("here/local.txt").exists());
}

#[test]
fn rejected_root_paths_keep_the_command_error_and_skip_confirmation() {
    let server = Server::new();
    let tmp = tempfile::tempdir().unwrap();
    for (args, subject) in [
        (&["rm", "/entry/.."][..], "远程路径"),
        (&["download", "--get-url", "/entry/.."], "远程源路径"),
    ] {
        let output = server
            .cli(tmp.path())
            .args(args)
            .args(["--format", "ndjson"])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("错误  {subject} /entry/..  ·  不能操作根目录\n")
        );
        let events = ndjson_events(output, args[0], 1);
        assert_eq!(events.len(), 2);
        assert_eq!(events[1]["error_code"], "command_failed");
    }
    assert!(server.mutations().is_empty());
}

#[test]
fn sync_scan_and_pagination_errors_have_distinct_exit_codes() {
    let server = Server::new();
    let tmp = tempfile::tempdir().unwrap();
    for (args, exit, reason) in [
        (["ls", "-p", "0"], 2, "invalid_arguments"),
        (["sync", "cloud:/missing", "target"], 1, "command_failed"),
        (["sync", "absent", "cloud:/"], 1, "command_failed"),
        (["sync", "here", "there"], 2, "invalid_arguments"),
    ] {
        let output = server
            .cli(tmp.path())
            .args(args)
            .args(["--format", "ndjson"])
            .output()
            .unwrap();
        let events = ndjson_events(output, args[0], exit);
        assert_eq!(events.len(), 2);
        assert_eq!(events[1]["error_code"], reason);
    }
    assert!(server.mutations().is_empty());
}

#[test]
fn conflicts_in_verify_preview_are_reported_without_execution_errors() {
    let server = Server::new();
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("src/nested")).unwrap();
    server.set("/", vec![file("id", "nested")]);
    for format in ["text", "json", "ndjson"] {
        let output = server
            .cli(tmp.path())
            .args([
                "sync", "-rn", "--verify", "src", "cloud:/", "--format", format,
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        let report: Value = match format {
            "text" => {
                assert!(String::from_utf8_lossy(&output.stdout).contains("! 冲突  nested"));
                continue;
            }
            "json" => serde_json::from_slice(&output.stdout).unwrap(),
            _ => ndjson_events(output, "sync", 0)
                .into_iter()
                .find(|e| e["event"] == "result")
                .unwrap()["result"]
                .clone(),
        };
        assert_eq!(report["failures"][0]["path"], "nested");
        assert_eq!(report["dryRun"], true);
    }
    let output = server
        .cli(tmp.path())
        .args(["sync", "-r", "--verify", "src", "cloud:/"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("同步失败: nested"));
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("全部失败"));
    assert!(server.mutations().is_empty());
}

#[test]
fn mkdir_reports_created_and_existing_directories() {
    let server = Server::new();
    let tmp = tempfile::tempdir().unwrap();
    for (args, expected, writes) in [
        (&["mkdir", "/docs"][..], "已创建目录  /docs/", 1),
        (&["mkdir", "-p", "/docs/a/b"], "已创建目录  /docs/a/b/", 3),
        (&["mkdir", "-p", "/docs/a/b/"], "目录已存在  /docs/a/b/", 3),
        (&["mkdir", "-p", "/"], "目录已存在  /", 3),
    ] {
        let output = server.cli(tmp.path()).args(args).output().unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{expected}\n")
        );
        assert_eq!(server.mutations().len(), writes);
    }
}

#[test]
fn rename_unchanged_checks_source_and_never_submits_an_update() {
    let server = Server::new();
    let tmp = tempfile::tempdir().unwrap();
    server.set("/", vec![file("id", "file"), folder("dir", "docs")]);
    for (path, name) in [("/file", "file"), ("/old/../docs/", "docs")] {
        for format in ["text", "json", "ndjson"] {
            let output = server
                .cli(tmp.path())
                .args(["rename", path, name, "--format", format])
                .output()
                .unwrap();
            assert!(
                output.status.success() && output.stderr.is_empty(),
                "{output:?}"
            );
            let result: Value = match format {
                "text" => {
                    assert_eq!(
                        String::from_utf8_lossy(&output.stdout),
                        format!("名称相同，无需重命名  {path}\n")
                    );
                    continue;
                }
                "json" => serde_json::from_slice(&output.stdout).unwrap(),
                _ => ndjson_events(output, "rename", 0)[1]["result"].clone(),
            };
            assert_eq!(result, json!({"status":"unchanged","name":name}));
        }
    }
    let missing = server
        .cli(tmp.path())
        .args(["rename", "/gone", "gone"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    assert!(missing.stdout.is_empty());
    assert!(server.mutations().is_empty());
}

#[test]
fn sync_stability_protects_directory_replacement_and_verified_cleanup() {
    for verify in [false, true] {
        let server = Server::new();
        let root = tempfile::tempdir().unwrap();
        server.set(
            "/",
            vec![folder("old", "movie.bin"), file("extra", "extra")],
        );
        server.set("old", vec![file("keep", "child")]);
        for dry in [true, false] {
            let mut cmd = server.sync_command(root.path());
            cmd.args([
                "-r",
                "--replace-directories",
                "--delete",
                "--stable-for",
                "60",
                "--format",
                "json",
            ]);
            if dry {
                cmd.arg("-n");
            } else {
                cmd.args(["--wait", "0"]);
            }
            if verify {
                cmd.arg("--verify");
            }
            let start = Instant::now();
            let report = super::sync_report(cmd.output().unwrap(), i32::from(!dry));
            assert!(start.elapsed() < Duration::from_secs(5));
            assert_eq!(report["failures"][0]["path"], "movie.bin");
            assert_eq!(report["failures"][0]["kind"], "file_unstable");
            assert_eq!(report["failures"][0]["retries"], 0);
            for field in [
                "uploaded",
                "skipped",
                "replacedDirs",
                "deleted",
                "deletedDirs",
            ] {
                assert_eq!(report[field], 0, "{report}");
            }
            assert!(server.mutations().is_empty());
        }
    }
}

#[test]
fn sync_stability_wait_is_shared_and_does_not_block_other_downloads() {
    let server = Server::new();
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target");
    std::fs::create_dir(&target).unwrap();
    for name in ["a", "b", "c", "extra"] {
        std::fs::write(target.join(name), b"previous").unwrap();
    }
    server.set(
        "/",
        ["a", "b", "c", "new"]
            .into_iter()
            .map(|name| file(name, name))
            .collect(),
    );
    let start = Instant::now();
    let report = super::sync_report(
        server
            .cli(root.path())
            .args([
                "sync",
                "cloud:/",
                "target",
                "--stable-for",
                "60",
                "--wait",
                "1",
                "--delete",
                "--format",
                "json",
                "-j",
                "1",
            ])
            .output()
            .unwrap(),
        1,
    );
    assert!(start.elapsed() < Duration::from_secs(3));
    assert_eq!(report["downloaded"], 1, "{report}");
    assert_eq!(report["failures"].as_array().unwrap().len(), 3);
    for failure in report["failures"].as_array().unwrap() {
        assert_eq!(failure["kind"], "file_unstable");
        assert!(failure["retries"].as_u64().unwrap() > 0);
    }
    for name in ["a", "b", "c", "extra"] {
        assert_eq!(std::fs::read(target.join(name)).unwrap(), b"previous");
    }
}

#[test]
fn sync_stability_defaults_exclusions_and_invalid_seconds() {
    let server = Server::new();
    let root = tempfile::tempdir().unwrap();
    for option in ["--stable-for", "--wait"] {
        for value in ["-1", "0.2", "foo", "4294967296"] {
            let output = server
                .sync_command(root.path())
                .args([option, value])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2));
        }
    }
    assert!(server.state.lock().unwrap().requests.is_empty());
    for args in [
        vec!["-n"],
        vec!["-n", "--stable-for", "60", "--exclude", "movie.bin"],
    ] {
        let report = super::sync_report(
            server
                .sync_command(root.path())
                .args(&args)
                .args(["--format", "json"])
                .output()
                .unwrap(),
            0,
        );
        assert_eq!(report["failures"], json!([]));
        assert_eq!(report["uploaded"], usize::from(args.len() == 1));
    }
    let output = server
        .sync_command(root.path())
        .args(["--stable-for", "60", "--wait", "0"])
        .output()
        .unwrap();
    let msg = String::from_utf8_lossy(&output.stderr);
    assert!(
        msg.contains("movie.bin") && msg.contains("尚未稳定") && msg.contains("重试 0 次"),
        "{msg}"
    );
}

#[test]
fn sync_counts_skipped_entries_in_text_and_only_source_files_in_reports() {
    use std::fs;
    let server = Server::new();
    server.set(
        "/",
        vec![
            folder("dir", "docs"),
            folder("empty", "empty"),
            file("a", "a"),
            file("b", "b"),
        ],
    );
    server.set("dir", vec![file("c", "c")]);
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir(root.join("empty")).unwrap();
    for path in ["a", "b", "docs/c"] {
        fs::write(root.join(path), b"data").unwrap();
    }
    for dry in [true, false] {
        let run = |format| {
            let mut cmd = server.cli(tmp.path());
            cmd.args(["sync", "-r", "--format", format, "src", "cloud:/"]);
            if dry {
                cmd.arg("-n");
            }
            cmd.output().unwrap()
        };
        let text = run("text");
        assert!(text.status.success());
        assert!(
            String::from_utf8(text.stdout)
                .unwrap()
                .contains("跳过 5 项")
        );
        let json = run("json");
        assert!(json.status.success());
        let report: Value = serde_json::from_slice(&json.stdout).unwrap();
        assert_eq!(report["skipped"], 3);
        assert!(report.get("skippedOther").is_none());
        let events = ndjson_events(run("ndjson"), "sync", 0);
        assert!(
            events
                .iter()
                .any(|e| e["event"] == "result" && e["result"]["skipped"] == 3)
        );
    }
    assert!(server.mutations().is_empty());
}
