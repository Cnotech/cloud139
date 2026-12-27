//! CLI 分页、部分失败和同步边界。所有写入均限于临时目录与回环服务。
use super::{Server, file, folder, isolate_cli, sync_report};
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn default_config_uses_working_directory_and_rejects_invalid_local_file() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let local = Server::new();
    let profile = root.join("cloud139rc.toml");
    fs::rename(local.save_profile(root), &profile).unwrap();
    let ls = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cloud139"));
        isolate_cli(&mut command, root);
        command.arg("ls").output().unwrap()
    };
    // Windows 的系统用户目录不保证受 HOME 控制，禁止回退读取真实配置。
    #[cfg(unix)]
    let global = {
        let global = Server::new();
        let dir = root.join(".config/cloud139");
        fs::create_dir_all(&dir).unwrap();
        fs::rename(global.save_profile(&dir), dir.join("cloud139rc.toml")).unwrap();
        global
    };
    assert!(ls().status.success());
    assert_eq!(local.state.lock().unwrap().requests.len(), 1);
    fs::write(&profile, "invalid toml").unwrap();
    assert_eq!(ls().status.code(), Some(1));
    #[cfg(unix)]
    {
        assert!(global.state.lock().unwrap().requests.is_empty());
        fs::remove_file(profile).unwrap();
        assert!(ls().status.success());
        assert_eq!(global.state.lock().unwrap().requests.len(), 1);
    }
}

#[test]
fn listing_validates_pagination_and_export_errors() {
    let temp = tempfile::tempdir().unwrap();
    let server = Server::new();
    let ls = |args: &[&str]| {
        server
            .cli(temp.path())
            .arg("ls")
            .args(args)
            .output()
            .unwrap()
    };
    for flag in ["-p", "-s"] {
        let output = ls(&[flag, "0"]);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            "错误  页码和每页数量必须大于 0\n"
        );
    }
    assert!(server.state.lock().unwrap().requests.is_empty());
    server.set("/", vec![file("a", "note")]);
    let output = ls(&["-p", "2", "--format", "json"]);
    assert!(output.status.success());
    let page: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"], json!([]));
    let output = ls(&["-R", "-p", "0", "-s", "0", "--format", "json"]);
    assert!(output.status.success());
    let tree: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(tree[0]["items"][0]["name"], "note");
    let output = ls(&["-o", "missing/list.json"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing/list.json"));
    assert!(!temp.path().join("missing").exists());
}

#[test]
fn recursive_listing_limits_directory_depth() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let mut parent = "/".to_owned();
    for n in 1..=256 {
        let id = format!("dir-{n}");
        server.set(&parent, vec![folder(&id, "d")]);
        parent = id;
    }
    let list = || {
        server
            .cli(temp.path())
            .args(["ls", "-R", "--format", "json"])
            .output()
            .unwrap()
    };
    let output = list();
    assert!(output.status.success());
    let tree: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(tree.len(), 257);
    server.set(&parent, vec![folder("one-too-many", "d")]);
    let output = list();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("层级过深"));
}

#[test]
fn directory_upload_continues_after_file_failure_but_stops_on_directory_failure() {
    for is_dir in [false, true] {
        let server = Server::new();
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        fs::create_dir(&source).unwrap();
        for name in ["a", "b", "c"] {
            if is_dir && name == "b" {
                fs::create_dir(source.join(name)).unwrap();
            } else {
                fs::write(source.join(name), b"data").unwrap();
            }
        }
        server.state.lock().unwrap().fail_name = Some("b".into());
        let output = server
            .cli(temp.path())
            .args(["upload", "source/"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&output.stderr);
        let names: Vec<_> = server
            .mutations()
            .into_iter()
            .map(|(_, body)| body["name"].clone())
            .collect();
        if is_dir {
            assert!(stderr.contains("创建目录 b 失败"), "{stderr}");
            assert_eq!(names, ["a", "b"]);
        } else {
            assert!(stderr.contains("成功 2 个，失败 1 个"), "{stderr}");
            assert_eq!(names, ["a", "b", "c"]);
        }
    }
}

#[test]
fn recursive_download_replaces_completed_file_and_stops_at_failure() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("download");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("a"), b"previous").unwrap();
    fs::write(target.join("b"), b"keep").unwrap();
    server.set("/", vec![file("1", "a"), file("2", "b"), file("3", "c")]);
    server.state.lock().unwrap().fail_download = Some("2".into());
    let rejected = server
        .cli(temp.path())
        .args(["download", "-r", "/"])
        .output()
        .unwrap();
    assert_eq!(rejected.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("--overwrite"));
    assert_eq!(fs::read(target.join("a")).unwrap(), b"previous");
    let output = server
        .cli(temp.path())
        .args(["download", "-r", "--overwrite", "/"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(fs::read(target.join("a")).unwrap(), b"data");
    assert_eq!(fs::read(target.join("b")).unwrap(), b"keep");
    assert!(!target.join("c").exists());
    let state = server.state.lock().unwrap();
    let ids: Vec<_> = state
        .requests
        .iter()
        .filter(|(path, _)| path == "/file/getDownloadUrl")
        .map(|(_, body)| body["fileId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["1", "2"]);
}

#[test]
fn sync_download_observes_mtime_tolerance_and_restores_timestamp() {
    use filetime::{FileTime, set_file_mtime};
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("target");
    fs::create_dir(&target).unwrap();
    let path = target.join("note");
    let mut item = file("id", "note");
    item["updatedAt"] = json!("2024-01-01T00:00:00Z");
    server.set("/", vec![item]);
    let stamp = 1_704_067_200;
    for offset in [2, 3] {
        fs::write(&path, b"same").unwrap();
        set_file_mtime(&path, FileTime::from_unix_time(stamp + offset, 0)).unwrap();
        let report = sync_report(
            server
                .cli(temp.path())
                .args(["sync", "--format", "json", "cloud:/", "target"])
                .output()
                .unwrap(),
            0,
        );
        let actual =
            FileTime::from_last_modification_time(&fs::metadata(&path).unwrap()).unix_seconds();
        if offset == 2 {
            assert_eq!(report["skipped"], 1);
            assert_eq!(fs::read(&path).unwrap(), b"same");
            assert_eq!(actual, stamp + 2);
        } else {
            assert_eq!(report["downloaded"], 1);
            assert_eq!(fs::read(&path).unwrap(), b"data");
            assert_eq!(actual, stamp);
        }
    }
}

#[test]
fn sync_preview_reports_conflict_and_delete_protects_excluded_descendants() {
    let server = Server::new();
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("target");
    fs::create_dir_all(target.join("nested")).unwrap();
    let keep = target.join("nested/file.keep");
    let extra = target.join("extra");
    fs::write(&keep, b"keep").unwrap();
    fs::write(&extra, b"remove").unwrap();
    server.set("/", vec![file("id", "nested")]);
    let sync = |args: &[&str], code| {
        sync_report(
            server
                .cli(temp.path())
                .args([
                    "sync",
                    "-r",
                    "--delete",
                    "--exclude",
                    "nested/*.keep",
                    "--format",
                    "json",
                ])
                .args(args)
                .args(["cloud:/", "target"])
                .output()
                .unwrap(),
            code,
        )
    };
    for (args, code) in [(&["-n"][..], 0), (&[][..], 1)] {
        let report = sync(args, code);
        assert_eq!(report["failures"][0]["path"], "nested");
        assert_eq!(report["changes"], json!([]));
        assert_eq!(report["deleted"], 0);
        assert_eq!(fs::read(&keep).unwrap(), b"keep");
        assert_eq!(fs::read(&extra).unwrap(), b"remove");
    }
    server.set("/", vec![]);
    let report = sync(&[], 0);
    assert_eq!(report["deleted"], 1);
    assert!(!extra.exists());
    assert_eq!(fs::read(&keep).unwrap(), b"keep");
}
