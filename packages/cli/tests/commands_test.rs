use cloud139::Config;
use httpmock::{Mock, prelude::*};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn command(profile: &Path, args: &[&str]) -> Output {
    cli(profile, args).output().unwrap()
}

fn cli(profile: &Path, args: &[&str]) -> Command {
    let root = profile.parent().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_cloud139"));
    command
        .current_dir(root)
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .env("USERPROFILE", root)
        .arg("--config")
        .arg(profile)
        .args(args);
    command
}

fn write_profile(root: &Path, server: &MockServer) -> PathBuf {
    let profile = root.join("profile.toml");
    {
        let mut cfg = Config::default();
        cfg.personal_cloud_host = Some(server.base_url());
        cfg.token_expire_time = Some(i64::MAX);
        cfg
    }
    .save_to(&profile)
    .unwrap();
    profile
}

fn mock_list<'a>(server: &'a MockServer, parent: &str, items: Value) -> Mock<'a> {
    server.mock(|when, then| {
        when.method(POST)
            .path_matches(r"^/file/(list|search)$")
            .json_body_includes(json!({"parentFileId": parent}).to_string());
        then.json_body(json!({"success": true, "data": {"items": items,"totalCount":items.as_array().unwrap().len()}}));
    })
}

fn mock_tree<'a>(server: &'a MockServer, items: Value) -> Mock<'a> {
    server.mock(|when, then| {
        when.method(POST).path("/file/search")
            .json_body_includes(json!({"recursive":true,"returnTotalCount":true,"parentFileId":"/"}).to_string());
        then.json_body(json!({"success":true,"data":{"totalCount":items.as_array().unwrap().len(),"items":items}}));
    })
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn quota_help_arguments_and_ndjson_failure() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("missing.toml");
    let help = command(&profile, &["quota", "--help"]);
    assert_success(&help);
    assert!(String::from_utf8_lossy(&help.stdout).contains("云空间"));
    assert!(String::from_utf8_lossy(&help.stdout).contains("用户名"));
    assert!(String::from_utf8_lossy(&help.stdout).contains("总容量超过 1 TB"));
    assert!(String::from_utf8_lossy(&help.stdout).contains("进度条"));
    assert_eq!(command(&profile, &["quota", "/"]).status.code(), Some(2));
    let output = command(&profile, &["quota", "--format", "ndjson"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with("错误  未找到登录配置"));
    assert!(stderr.contains("\n提示  ") && stderr.contains("cloud139 login qrcode"));
    assert!(!stderr.contains(['❌', '💡', '\x1b']));
    let events: Vec<Value> = serde_json::Deserializer::from_slice(&output.stdout)
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "command_started");
    assert_eq!(events[1]["event"], "command_finished");
    assert_eq!(events[1]["command"], "quota");
    assert_eq!(events[1]["exit_code"], 1);
}

#[test]
fn upload_without_parts_accepts_zero_bytes_or_existing_content_only() {
    for (bytes, exists, code) in [("", false, 0), ("data", true, 0), ("data", false, 1)] {
        let server = MockServer::start();
        let temp = tempfile::tempdir().unwrap();
        let profile = write_profile(temp.path(), &server);
        std::fs::write(temp.path().join("data.bin"), bytes).unwrap();
        let list = mock_list(&server, "/", json!([]));
        let create = server.mock(|when, then| {
            when.method(POST).path("/file/create").json_body_includes(
                json!({
                    "size":bytes.len(),
                    "partInfos":[{"partNumber":1,"partSize":bytes.len(),"parallelHashCtx":{"partOffset":0}}]
                })
                .to_string(),
            );
            then.json_body(json!({"success":true,"data":{
                "fileId":"new","fileName":"data.bin","rapidUpload":false,"exist":exists
            }}));
        });
        let unexpected = server.mock(|when, then| {
            when.any_request();
            then.status(400);
        });
        let output = command(&profile, &["upload", "data.bin"]);
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        if code == 1 {
            assert!(String::from_utf8_lossy(&output.stderr).contains("服务端未确认秒传"));
        }
        list.assert_calls(1);
        create.assert_calls(1);
        unexpected.assert_calls(0);
    }
}

#[test]
fn upload_uses_configured_part_size_and_short_tail() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = write_profile(temp.path(), &server);
    let mut config = Config::load_from_path(&profile).unwrap();
    config.custom_upload_part_size = 2;
    config.save_to(&profile).unwrap();
    std::fs::write(temp.path().join("data.bin"), b"abcde").unwrap();
    let list = mock_list(&server, "/", json!([]));
    let create = server.mock(|when, then| {
        when.method(POST).path("/file/create").json_body_includes(
            json!({
                "name":"renamed.bin", "parentFileId":"/", "size":5, "partInfos":[
                    {"partNumber":1,"partSize":2,"parallelHashCtx":{"partOffset":0}},
                    {"partNumber":2,"partSize":2,"parallelHashCtx":{"partOffset":2}},
                    {"partNumber":3,"partSize":1,"parallelHashCtx":{"partOffset":4}}
                ]
            })
            .to_string(),
        );
        then.json_body(json!({"success":true,"data":{
            "fileId":"new","fileName":"renamed.bin","uploadId":"upload","partInfos":[
                {"partNumber":1,"uploadUrl":server.url("/1")},
                {"partNumber":2,"uploadUrl":server.url("/2")},
                {"partNumber":3,"uploadUrl":server.url("/3")}
            ]
        }}));
    });
    let parts = [("/1", "ab"), ("/2", "cd"), ("/3", "e")].map(|(path, bytes)| {
        server.mock(|when, then| {
            when.method(PUT).path(path).body(bytes);
            then.status(200);
        })
    });
    let complete = server.mock(|when, then| {
        when.method(POST).path("/file/complete");
        then.json_body(json!({"success":true}));
    });
    let output = command(
        &profile,
        &["upload", "--format", "ndjson", "data.bin", "/renamed.bin"],
    );
    assert_success(&output);
    let finish = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|event| event["event"] == "transfer_finished")
        .unwrap();
    assert_eq!(finish["bytes_confirmed"], 5);
    assert_eq!(finish["bytes_processed"], 5);
    list.assert_calls(1);
    create.assert_calls(1);
    for part in parts {
        part.assert_calls(1);
    }
    complete.assert_calls(1);
}

#[test]
fn recursive_listing_limits_total_entries() {
    use std::fmt::Write;
    // 用紧凑响应模拟大目录，避免为十万条 mock 数据逐项构造 JSON 对象。
    let mut body = String::from(r#"{"success":true,"data":{"items":["#);
    for n in 0..=100_000 {
        if n > 0 {
            body.push(',');
        }
        write!(
            body,
            r#"{{"parentFileId":"/","fileId":"id{n}","name":"f{n}","type":"file"}}"#
        )
        .unwrap();
        if n < 99_999 {
            continue;
        }
        let server = MockServer::start();
        let temp = tempfile::tempdir().unwrap();
        let profile = write_profile(temp.path(), &server);
        let list = server.mock(|when, then| {
            when.method(POST).path("/file/search");
            then.body(format!("{body}],\"totalCount\":{}}}}}", n + 1));
        });
        let output = command(&profile, &["ls", "-R", "--format", "json"]);
        list.assert_calls(1);
        if n == 99_999 {
            assert_success(&output);
            assert!(
                std::str::from_utf8(&output.stdout)
                    .unwrap()
                    .contains(r#""total":100000"#)
            );
        } else {
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr).contains("目录条目超过安全上限"));
        }
    }
}

#[test]
fn cli_explains_transfer_preconditions_without_mutating_remote_entries() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = write_profile(temp.path(), &server);
    let root = mock_list(
        &server,
        "/",
        json!([
            {"fileId":"note","name":"note.txt","type":"file"},
            {"fileId":"docs","name":"docs","type":"folder"}
        ]),
    );
    let docs = mock_list(
        &server,
        "docs",
        json!([{"fileId":"existing","name":"note.txt","type":"file"}]),
    );
    let mutations = server.mock(|when, then| {
        when.method(POST)
            .path_matches("^/(file/(batchCopy|create)|recyclebin/batchTrash)");
        then.status(500);
    });
    let source = temp.path().join("source");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("note.txt"), b"local").unwrap();

    for (args, exit, expected) in [
        (
            &["cp", "/note.txt", "/docs"][..],
            1,
            &["如要允许同名文件冲突，请使用 --force 参数确认继续"][..],
        ),
        (
            &["rm", "--yes", "/docs"][..],
            1,
            &["删除目录需要显式指定 -r / --recursive"][..],
        ),
        (
            &["download", "/docs", "output"][..],
            1,
            &["下载目录需要显式指定 -r / --recursive"][..],
        ),
        (
            &["upload", "source/", "/"][..],
            1,
            &[
                "目录上传未完成",
                "上传 note.txt 失败",
                "如需由云端为同名新文件分配名称，请使用 --force 参数确认继续",
            ][..],
        ),
        (
            &["sync", "cloud:/", "cloud:/docs"][..],
            2,
            &["SRC 和 DEST 都是云端路径，请使用 cp/mv 命令"][..],
        ),
    ] {
        let output = command(&profile, args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(exit), "{args:?}: {stderr}");
        for message in expected {
            assert!(stderr.contains(message), "{args:?}: {stderr}");
        }
    }
    assert!(!temp.path().join("output").exists());
    root.assert_calls(4);
    docs.assert_calls(1);
    mutations.assert_calls(0);
}

#[test]
fn cli_preserves_config_and_warns_when_refresh_credentials_are_unavailable() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile.toml");
    {
        let mut cfg = Config::default();
        cfg.personal_cloud_host = Some(server.base_url());
        cfg.token_expire_time = Some(0);
        cfg
    }
    .save_to(&profile)
    .unwrap();
    let original = std::fs::read(&profile).unwrap();
    let root = mock_list(
        &server,
        "/",
        json!([{"fileId":"note","name":"note.txt","type":"file"}]),
    );

    let output = command(&profile, &["ls", "/", "--format", "json"]);

    assert_success(&output);
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["items"][0]["name"], "note.txt");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("自动续期失败（继续使用现有 Token）"),
        "{stderr}"
    );
    assert_eq!(std::fs::read(&profile).unwrap(), original);
    root.assert_calls(1);
}

#[test]
fn ls_renders_entries_and_writes_json_for_both_listing_modes() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = write_profile(temp.path(), &server);
    let items = json!([
        {"fileId": "docs", "name": "docs", "type": "folder"},
        {"fileId": "file", "name": "note.txt", "type": "file", "size": 2048,
         "updatedAt": "2026-01-10T11:00:00+08:00",
         "thumbnailUrls": [{"style":"Large","url":"signed-preview"}],
         "contentHash": "example-hash", "contentHashAlgorithm": "SHA256"},
        {"fileId": "legacy", "name": "legacy.txt", "type": "file",
         "updatedAt": "2026-01-10 11:00:00"},
    ]);
    let mut recursive = items.clone();
    for item in recursive.as_array_mut().unwrap() {
        item["parentFileId"] = json!("/");
    }
    recursive
        .as_array_mut()
        .unwrap()
        .push(json!({"fileId":"child","name":"项目 计划.txt","type":"file","parentFileId":"docs"}));
    let tree_request = mock_tree(&server, recursive);
    let root = mock_list(&server, "/", items);

    let output = command(&profile, &["ls", "/", "-s", "10", "-o", "page.json"]);
    assert_success(&output);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout,
        "-\t\t/docs/\n2 KB\t2026-01-10 11:00:00\t/note.txt\n?\t2026-01-10 11:00:00\t/legacy.txt\n"
    );
    let page: Value =
        serde_json::from_slice(&std::fs::read(temp.path().join("page.json")).unwrap()).unwrap();
    assert_eq!(page["page"], 1);
    assert_eq!(page["page_size"], 10);
    assert_eq!(page["total"], 3);
    assert_eq!(page["items"][0]["type"], "folder");
    assert!(page["items"][0].get("content_hash").is_none());
    assert_eq!(page["items"][1]["type"], "file");
    assert_eq!(page["items"][1]["content_hash"], "example-hash");
    assert_eq!(page["items"][1]["modified"], "2026-01-10 03:00:00");
    assert_eq!(page["items"][2]["modified"], page["items"][1]["modified"]);
    assert_eq!(page["items"][0]["size"], 0);
    assert_eq!(page["items"][0]["modified"], "");
    assert!(!page.to_string().contains("signed-preview"));

    let output = command(&profile, &["ls", "-R", "/", "-o", "tree.json"]);
    assert_success(&output);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("-\t\t/docs/\n"));
    assert_eq!(stdout.matches("2026-01-10 11:00:00").count(), 2);
    let tree: Value =
        serde_json::from_slice(&std::fs::read(temp.path().join("tree.json")).unwrap()).unwrap();
    assert_eq!(tree[0]["path"], "/");
    assert_eq!(tree[0]["items"][1]["modified"], "2026-01-10 03:00:00");
    assert_eq!(
        tree[0]["items"][2]["modified"],
        tree[0]["items"][1]["modified"]
    );
    assert!(tree[0].get("page").is_none());
    assert_eq!(tree[1]["path"], "/docs");
    assert_eq!(tree[1]["items"][0]["path"], "/docs/项目 计划.txt");
    root.assert_calls(1);
    tree_request.assert_calls(1);
}

#[test]
fn mkdir_parents_accepts_existing_directory_and_single_mode_rejects_it() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = write_profile(temp.path(), &server);
    let root = mock_list(
        &server,
        "/",
        json!([{"fileId":"docs","name":"docs","type":"folder"}]),
    );
    let create = server.mock(|when, then| {
        when.method(POST).path("/file/create");
        then.status(500);
    });

    let ready = command(&profile, &["mkdir", "-p", "/docs"]);
    assert_success(&ready);
    assert_eq!(
        String::from_utf8(ready.stdout).unwrap(),
        "目录已存在  /docs/\n"
    );
    let output = command(&profile, &["mkdir", "/docs"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("远程目录 /docs 已存在"));
    root.assert_calls(2);
    create.assert_calls(0);
}

#[test]
fn rm_resolves_once_before_confirmation_and_only_trashes_on_approval() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = write_profile(temp.path(), &server);
    let root = mock_list(
        &server,
        "/",
        json!([{"fileId":"file","name":"note.txt","type":"file"}]),
    );
    let trash = server.mock(|when, then| {
        when.method(POST)
            .path("/recyclebin/batchTrash")
            .json_body(json!({"fileIds":["file"]}));
        then.json_body(json!({"success":true,"data":{"taskId":"task"}}));
    });
    let task = mock_file_task(&server);

    let answer = |input: &str| {
        let mut child = cli(&profile, &["rm", "/note.txt"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert_success(&output);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(stderr.matches("[y/N]").count(), 1, "{stderr}");
        assert_eq!(
            stderr.lines().next(),
            Some("确认将 /note.txt 移入回收站？ [y/N] ")
        );
        output
    };
    for input in ["\n", "N\n", "yesterday\ny\n"] {
        let output = answer(input);
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).lines().last(),
            Some("已取消删除")
        );
    }
    root.assert_calls(3);
    trash.assert_calls(0);

    for input in ["y\n", " Y \r\n", "yes\n"] {
        let output = answer(input);
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            "已移入回收站  /note.txt\n"
        );
    }
    for flag in ["--yes", "-y"] {
        let output = command(&profile, &["rm", flag, "/note.txt"]);
        assert_success(&output);
        assert!(!String::from_utf8_lossy(&output.stderr).contains("[y/N]"));
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            "已移入回收站  /note.txt\n"
        );
    }
    root.assert_calls(8);
    trash.assert_calls(5);
    task.assert_calls(5);
}

fn mock_file_task(server: &MockServer) -> httpmock::Mock<'_> {
    server.mock(|when, then| {
        when.method(POST)
            .path("/task/get")
            .json_body(json!({"taskId":"task"}));
        then.json_body(json!({"success":true,"data":{
            "taskInfo":{"taskId":"task","status":"Succeed"},
            "batchFileResults":[{"fileId":"file","errCode":"0000"}]
        }}));
    })
}

#[test]
fn copy_move_and_rename_send_the_expected_file_id() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = write_profile(temp.path(), &server);
    let _root = mock_list(
        &server,
        "/",
        json!([
            {"fileId": "docs", "name": "docs", "type": "folder"},
            {"fileId": "file", "name": "note.txt", "type": "file"}
        ]),
    );
    let _docs = mock_list(&server, "docs", json!([]));
    let task = mock_file_task(&server);
    for (args, endpoint, body) in [
        (
            ["cp", "/note.txt", "/docs"],
            "/file/batchCopy",
            json!({"fileIds":["file"],"toParentFileId":"docs"}),
        ),
        (
            ["mv", "/note.txt", "/docs"],
            "/file/batchMove",
            json!({"fileIds":["file"],"toParentFileId":"docs"}),
        ),
        (
            ["rename", "/note.txt", "new.txt"],
            "/file/update",
            json!({"fileId":"file","name":"new.txt"}),
        ),
    ] {
        let request = server.mock(|when, then| {
            when.method(POST)
                .path(endpoint)
                .json_body_includes(body.to_string());
            if args[0] == "rename" {
                then.json_body(json!({"success":true,"data":{"fileId":"file","type":"file","name":"assigned.txt","parentFileId":"/"}}));
            } else {
                then.json_body(json!({"success":true,"data":{"taskId":"task"}}));
            }
        });
        let result = command(&profile, &args);
        assert_success(&result);
        let label = match args[0] {
            "cp" => "复制完成",
            "mv" => "移动完成",
            _ => "重命名完成",
        };
        let target = if args[0] == "rename" {
            "assigned.txt"
        } else {
            "/docs/"
        };
        assert_eq!(
            String::from_utf8(result.stdout).unwrap(),
            format!("{label}  /note.txt → {target}\n")
        );
        assert!(result.stderr.is_empty());
        request.assert_calls(1);
    }
    task.assert_calls(2);
}

#[test]
fn copy_partial_success_is_an_error_without_a_success_line() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = write_profile(temp.path(), &server);
    let _root = mock_list(
        &server,
        "/",
        json!([
            {"fileId":"a","name":"a","type":"file"},
            {"fileId":"b","name":"b","type":"file"},
            {"fileId":"dir","name":"dir","type":"folder"}
        ]),
    );
    let _dir = mock_list(&server, "dir", json!([]));
    let submit = server.mock(|when, then| {
        when.method(POST).path("/file/batchCopy");
        then.json_body(json!({"success":true,"data":{"taskId":"t"}}));
    });
    let query = server.mock(|when,then|{
        when.method(POST).path("/task/get").json_body(json!({"taskId":"t"}));
        then.json_body(json!({"success":true,"code":"0000","data":{
            "taskInfo":{"taskId":"t","status":"PartialSucceed","progress":100,"code":null},
            "batchFileResults":[{"fileId":"a","errCode":"0000"},{"fileId":"b","errCode":"04000002","message":"请求参数不合法"}]
        }}));
    });
    let output = command(&profile, &["cp", "/a", "/b", "/dir"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("复制部分成功") && stderr.contains("04000002"),
        "{stderr}"
    );
    submit.assert_calls(1);
    query.assert_calls(1);
}

#[test]
fn invalid_login_preserves_existing_profile() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile.toml");
    std::fs::write(&profile, "原有配置").unwrap();
    for flag in ["-t", "--token"] {
        let output = command(&profile, &["login", flag, "!invalid-test-token!"]);
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.starts_with("错误  Token 格式错误"));
        assert!(!stderr.contains("!invalid-test-token!"));
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), "原有配置");
    }
}

#[test]
fn failed_qr_login_preserves_existing_profile() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile.toml");
    std::fs::write(&profile, "原有配置").unwrap();
    let output = command(&profile, &["login", "qrcode"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("终端"));
    assert_eq!(std::fs::read_to_string(profile).unwrap(), "原有配置");
}

#[test]
fn sync_preview_displays_text_summary_in_both_modes_without_uploading() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = write_profile(temp.path(), &server);
    let source = temp.path().join("source");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("note.txt"), "test").unwrap();
    let root = mock_list(&server, "/", json!([]));
    let create = server.mock(|when, then| {
        when.method(POST).path("/file/create");
        then.status(500);
    });

    let summary = command(&profile, &["sync", "-n", "source", "cloud:/"]);
    assert_success(&summary);
    let stdout = String::from_utf8(summary.stdout).unwrap();
    assert_eq!(
        stdout,
        "同步预览  source → cloud:/\n+ 新增  note.txt\n新增 1 项  ·  未执行更改\n"
    );

    let verify = command(&profile, &["sync", "-n", "--verify", "source", "cloud:/"]);
    assert_success(&verify);
    let stdout = String::from_utf8(verify.stdout).unwrap();
    assert!(stdout.contains("校验预览  source → cloud:/"));
    root.assert_calls(2);
    create.assert_calls(0);
}

#[cfg(windows)]
#[test]
fn sync_shortens_windows_paths_only_in_text_output() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = write_profile(temp.path(), &server);
    let source = temp.path().join("资料");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("note.txt"), "test").unwrap();
    let source = source.canonicalize().unwrap();
    let raw = source.to_str().unwrap();
    let visible = raw.strip_prefix(r"\\?\").unwrap();
    let _root = mock_list(&server, "/", json!([]));
    let text = command(&profile, &["sync", "-n", raw, "cloud:/"]);
    assert_success(&text);
    assert!(
        String::from_utf8(text.stdout)
            .unwrap()
            .starts_with(&format!("同步预览  {visible} → cloud:/"))
    );
    let json = command(
        &profile,
        &["sync", "-n", raw, "cloud:/", "--format", "json"],
    );
    assert_success(&json);
    assert_eq!(
        serde_json::from_slice::<Value>(&json.stdout).unwrap()["source"],
        raw
    );
}

#[test]
fn listing_formats_use_the_expected_stdout_and_keep_json_file_export() {
    let server = MockServer::start();
    let temp = tempfile::tempdir().unwrap();
    let profile = write_profile(temp.path(), &server);
    let items = json!([
        {"fileId": "dir", "name": "empty", "type": "folder"},
        {"fileId": "file", "name": "文件.txt", "type": "file", "size": 4}
    ]);
    let mut recursive = items.clone();
    for item in recursive.as_array_mut().unwrap() {
        item["parentFileId"] = json!("/");
    }

    let tree_request = mock_tree(&server, recursive);
    let root = mock_list(&server, "/", items);

    let default = command(&profile, &["ls", "/", "-s", "10"]);
    assert_success(&default);
    let text = command(&profile, &["--format", "text", "ls", "/", "-s", "10"]);
    assert_success(&text);
    assert_eq!(text.stdout, default.stdout);
    assert!(String::from_utf8_lossy(&text.stdout).contains("文件.txt"));

    for (mode, export_name) in [("json", "page-json.json"), ("ndjson", "page-ndjson.json")] {
        let output = command(
            &profile,
            &["ls", "/", "-s", "10", "-o", export_name, "--format", mode],
        );
        assert_success(&output);
        assert!(output.stdout.ends_with(b"\n"));
        let records: Vec<Value> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let file: Value =
            serde_json::from_slice(&std::fs::read(temp.path().join(export_name)).unwrap()).unwrap();
        assert_eq!(file["path"], "/");
        assert_eq!(file["items"][0]["path"], "/empty");
        assert_eq!(file["items"][1]["name"], "文件.txt");
        assert_eq!(file["items"][1]["path"], "/文件.txt");
        assert_eq!(file["total"], 2);
        assert_eq!(file["page"], 1);
        assert_eq!(file["page_size"], 10);
        if mode == "json" {
            assert_eq!(records, [file]);
        } else {
            let names: Vec<_> = records
                .iter()
                .map(|event| event["event"].as_str().unwrap())
                .collect();
            assert_eq!(
                names,
                [
                    "command_started",
                    "list_directory",
                    "list_entry",
                    "list_entry",
                    "command_finished"
                ]
            );
            assert!(
                records
                    .iter()
                    .all(|event| event["schema_version"] == 1 && event["command"] == "ls")
            );
            for field in ["path", "page", "page_size", "total"] {
                assert_eq!(records[1][field], file[field]);
            }
            for (entry, item) in records[2..4].iter().zip(file["items"].as_array().unwrap()) {
                assert_eq!(entry["directory"], "/");
                assert_eq!(entry["entry"], *item);
            }
            assert_eq!(records[4]["exit_code"], 0);
        }
    }

    let tree = command(
        &profile,
        &["--format", "json", "ls", "-R", "/", "-o", "tree-json.json"],
    );
    assert_success(&tree);
    let stdout = String::from_utf8(tree.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1);
    let tree: Value = serde_json::from_str(&stdout).unwrap();
    let export: Value =
        serde_json::from_slice(&std::fs::read(temp.path().join("tree-json.json")).unwrap())
            .unwrap();
    assert_eq!(tree, export);
    assert_eq!(tree.as_array().unwrap().len(), 2);
    assert_eq!(tree[1]["path"], "/empty");
    assert_eq!(tree[1]["items"], json!([]));
    root.assert_calls(4);
    tree_request.assert_calls(1);
}

#[test]
fn search_preflight_keeps_credentials_and_output_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("none.toml");
    let help = command(&profile, &["search", "--help"]);
    assert_success(&help);
    assert!(String::from_utf8_lossy(&help.stdout).contains("cloud139 download -r"));
    assert_eq!(command(&profile, &["search"]).status.code(), Some(2));
    let invalid = command(
        &profile,
        &[
            "search", "--format", "ndjson", "-p", "0", "合同", "-o", "out.json",
        ],
    );
    assert_eq!(invalid.status.code(), Some(2));
    let events: Vec<Value> = std::str::from_utf8(&invalid.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["command"], "search");
    assert_eq!(events[1]["error_code"], "invalid_arguments");
    let conflict = command(
        &profile,
        &["search", "-o", "out.json", "--log-file", "out.json", "合同"],
    );
    assert_eq!(conflict.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("搜索输出文件冲突"));
    assert!(!tmp.path().join("out.json").exists());
}

#[test]
fn global_format_preserves_parser_output_and_preflight_exit_codes() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("missing.toml");

    for args in [
        &["--format", "ndjson", "--help"][..],
        &["sync", "--format", "ndjson", "--help"],
        &["--format", "ndjson", "--version"],
    ] {
        let output = command(&missing, args);
        assert_success(&output);
        assert!(output.stderr.is_empty());
        assert!(String::from_utf8_lossy(&output.stdout).contains("cloud139"));
        assert!(!String::from_utf8_lossy(&output.stdout).contains("command_started"));
    }

    for args in [
        &["--format", "xml", "ls"][..],
        &["ls", "--format", "xml"],
        &["--format", "ndjson", "sync", "missing-dest"],
    ] {
        let output = command(&missing, args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }

    let output = command(&missing, &["--format", "ndjson", "sync", "local", "local"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(!output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let events: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        events,
        [
            json!({"schema_version": 1, "command": "sync", "event": "command_started"}),
            json!({"schema_version": 1, "command": "sync", "event": "command_finished",
            "exit_code": 2, "error_code": "invalid_arguments"}),
        ]
    );
    assert!(!missing.exists());
}

#[test]
fn config_errors_never_print_toml_or_credentials() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("config.toml");
    std::fs::write(
        &path,
        "authorization = 'secret-access' garbage\naccount = 'secret-account'",
    )
    .unwrap();
    let output = command(&path, &["ls", "/"]);
    assert!(!output.status.success());
    let message = format!(
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(message.contains("第 1 行"), "{message}");
    assert!(!message.contains("secret-"));
}

#[test]
fn login_requires_either_qrcode_or_token() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile.toml");
    let help = command(&profile, &["login", "--help"]);
    assert_success(&help);
    let usage = String::from_utf8(help.stdout).unwrap();
    assert!(usage.contains("cloud139 login qrcode [OPTIONS]"));
    assert!(usage.contains("cloud139 login -t <TOKEN> [OPTIONS]"));
    assert!(usage.contains("请勿分享二维码"));
    assert!(!usage.contains("sms") && usage.contains("--token"));
    for args in [
        &["login"][..],
        &["login", "qr"],
        &["login", "sms"],
        &["login", "-t"],
        &["login", "--token", "secret-token", "qrcode"],
        &["login", "qrcode", "-t", "secret-token"],
    ] {
        let output = command(&profile, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(!String::from_utf8_lossy(&output.stderr).contains("secret-token"));
    }
    assert!(!profile.exists());
}

#[test]
fn qr_login_rejects_redirected_stderr_without_network_or_writes() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile.toml");
    let output = command(
        &profile,
        &[
            "login",
            "--format",
            "json",
            "qrcode",
            "--log-file",
            "qr.log",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("终端"));
    assert!(output.stdout.is_empty());
    let trace = std::fs::read_to_string(temp.path().join("qr.log")).unwrap();
    assert!(!trace.contains("event=http_request_start"));
    assert!(!profile.exists());
}
