//! 诊断必须指出具体的失败对象，不受其他操作参数干扰。
use super::{Server, file, folder};
use std::fs;
use std::process::Output;

fn diagnostic(output: Output, code: i32) -> String {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.starts_with("错误  "), "{text}");
    assert!(!text.contains(['\x1b', '❌', '💡']), "{text}");
    assert!(
        !text.contains("其他错误") && !text.contains("IO 错误"),
        "{text}"
    );
    text
}

#[test]
fn missing_paths_distinguish_source_target_and_first_missing_parent() {
    let s = Server::new();
    s.set("/", vec![file("src", "ok"), folder("dir", "docs")]);
    let tmp = tempfile::tempdir().unwrap();
    for (args, expected) in [
        (&["ls", "/gone"][..], "远程目录 /gone 不存在"),
        (&["ls", "-R", "/gone"], "远程目录 /gone 不存在"),
        (&["rm", "/gone"], "远程路径 /gone 不存在"),
        (&["rename", "/gone", "new"], "远程源路径 /gone 不存在"),
        (&["download", "/gone", "out"], "远程源路径 /gone 不存在"),
        (&["cp", "/ok", "/gone"], "远程目标目录 /gone 不存在"),
        (&["mv", "/ok", "/gone"], "远程目标目录 /gone 不存在"),
        (&["cp", "/ok", "/gone", "/docs"], "远程源路径 /gone 不存在"),
        (&["mv", "/ok", "/gone", "/docs"], "远程源路径 /gone 不存在"),
        (
            &["mkdir", "/docs/gone/a/b"],
            "远程父目录 /docs/gone 不存在\n提示  使用 -p 自动创建缺失的父目录",
        ),
    ] {
        let msg = diagnostic(s.cli(tmp.path()).args(args).output().unwrap(), 1);
        assert_eq!(msg, format!("错误  {expected}\n"), "{args:?}");
    }
    let msg = diagnostic(
        s.cli(tmp.path())
            .args(["sync", "absent", "cloud:/docs"])
            .output()
            .unwrap(),
        1,
    );
    assert_eq!(msg, "错误  本地源路径 absent 不存在\n");
    assert!(!tmp.path().join("out").exists());
    assert!(s.mutations().is_empty());
}

#[test]
fn directory_conflicts_never_suggest_force_even_when_already_supplied() {
    let s = Server::new();
    s.set(
        "/",
        vec![
            file("one", "a"),
            folder("two", "b"),
            folder("three", "docs"),
        ],
    );
    s.set("three", vec![folder("dir", "a"), file("file", "b")]);
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("a"), b"test").unwrap();
    for (args, target) in [
        (&["cp", "/a", "/docs"][..], "/docs/a"),
        (&["cp", "--force", "/b", "/docs"], "/docs/b"),
        (&["mv", "--force", "/a", "/docs"], "/docs/a"),
        (&["rename", "--force", "/a", "b"], "/b"),
        (&["rename", "/b", "a"], "/a"),
        (&["upload", "-f", "a", "/docs/"], "/docs/a"),
    ] {
        let msg = diagnostic(s.cli(tmp.path()).args(args).output().unwrap(), 1);
        assert!(
            !msg.contains("本地源路径") && !msg.contains("远程源路径"),
            "{msg}"
        );
        assert!(
            msg.contains(&format!("远程目标 {target} 已存在同名")),
            "{msg}"
        );
        let hint = if args[0] == "rename" {
            "请使用其他名称"
        } else {
            "请更换目标目录或重命名源条目"
        };
        assert!(msg.contains(hint) && !msg.contains("--force"), "{msg}");
    }
    let msg = diagnostic(
        s.cli(tmp.path())
            .args(["upload", "a", "/docs/b"])
            .output()
            .unwrap(),
        1,
    );
    assert!(msg.contains("远程目标文件 /docs/b 已存在"), "{msg}");
    assert_eq!(msg.matches("--force").count(), 1);
    fs::create_dir(tmp.path().join("b")).unwrap();
    for args in [
        vec!["upload", "b", "/docs"],
        vec!["upload", "-f", "b", "/docs"],
    ] {
        let msg = diagnostic(s.cli(tmp.path()).args(args).output().unwrap(), 1);
        assert!(msg.contains("远程路径 /docs/b 是文件"), "{msg}");
        assert!(msg.contains("请重命名已有文件或更换上传目标目录"), "{msg}");
        assert!(!msg.contains("--force"), "{msg}");
    }
    assert!(s.mutations().is_empty());
}

#[test]
fn local_write_failures_identify_the_actual_destination() {
    let s = Server::new();
    s.set("/", vec![folder("d", "docs")]);
    s.set("d", vec![file("id", "note.txt")]);
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("out/docs/note.txt")).unwrap();
    fs::write(tmp.path().join("occupied"), b"original").unwrap();
    for (args, expected) in [
        (&["download", "-r", "/docs", "out"][..], "已存在同名目录"),
        (
            &["download", "-r", "/docs", "occupied"],
            "本地目标 occupied 已存在同名文件",
        ),
        (
            &["ls", "-o", "absent/list.json", "/"],
            "无法写入列表文件 absent/list.json  ·  路径不存在",
        ),
    ] {
        let msg = diagnostic(s.cli(tmp.path()).args(args).output().unwrap(), 1);
        assert!(msg.contains(expected), "{msg}");
        if args[0] == "download" {
            assert!(msg.contains("请重命名已有条目或更换下载目标目录"), "{msg}");
            assert!(!msg.contains("--overwrite"), "{msg}");
        }
        if args.last() == Some(&"out") {
            assert!(
                msg.contains(
                    &*std::path::Path::new("out")
                        .join("docs")
                        .join("note.txt")
                        .to_string_lossy()
                ),
                "{msg}"
            );
        }
    }
    assert_eq!(fs::read(tmp.path().join("occupied")).unwrap(), b"original");
    assert!(s.mutations().is_empty());
}

#[test]
fn upload_failures_keep_each_path_and_its_own_hint() {
    let server = Server::new();
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("a"), b"local").unwrap();
    fs::write(src.join("b"), b"local").unwrap();
    for mixed in [true, false] {
        let first = if mixed {
            folder("id1", "a")
        } else {
            file("id1", "a")
        };
        server.set("/", vec![first, file("id2", "b")]);
        let msg = diagnostic(
            server
                .cli(tmp.path())
                .args(["upload", "src/", "/"])
                .output()
                .unwrap(),
            1,
        );
        let lines: Vec<_> = msg.lines().collect();
        assert_eq!(
            lines[0],
            "错误  本地源路径 src/  ·  目录上传未完成，失败 2 个"
        );
        assert_eq!(msg.matches("本地源路径").count(), 1, "{msg}");
        assert!(lines[1].starts_with("错误  上传 a 失败"), "{msg}");
        if mixed {
            assert!(
                lines[2].starts_with("提示  涉及目录") && !lines[2].contains("--force"),
                "{msg}"
            );
        }
        assert!(
            lines[lines.len() - 2].starts_with("错误  上传 b 失败"),
            "{msg}"
        );
        assert!(lines.last().unwrap().contains("--force"));
        assert_eq!(msg.matches("--force").count(), 1);
        assert_eq!(lines.len(), if mixed { 5 } else { 4 });
    }
    assert!(server.mutations().is_empty());
}

#[test]
fn sync_distinguishes_failed_and_partially_completed_transfers() {
    let server = Server::new();
    let tmp = tempfile::tempdir().unwrap();
    server.state.lock().unwrap().fail_download = Some("bad".into());
    for partial in [false, true] {
        let mut entries = vec![file("bad", "bad.txt")];
        if partial {
            entries.push(file("good", "good.txt"));
        }
        server.set("/", entries);
        let output = server
            .cli(tmp.path())
            .args(["sync", "cloud:/", "out"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            stdout.starts_with(if partial {
                "部分完成  "
            } else {
                "全部失败  "
            }),
            "{stdout}"
        );
        assert!(stdout.contains("失败 1 项"));
    }
}

#[test]
fn verified_sync_counts_created_directories_alongside_conflicts() {
    let server = Server::new();
    let tmp = tempfile::tempdir().unwrap();
    server.set("/", vec![file("id", "conflict")]);
    for name in ["conflict", "empty"] {
        fs::create_dir_all(tmp.path().join("src").join(name)).unwrap();
    }
    let output = server
        .cli(tmp.path())
        .args(["sync", "-r", "--verify", "src", "cloud:/"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.starts_with("部分完成  ") && stdout.contains("建目录 1 项，失败 1 项"),
        "{stdout}"
    );
}
