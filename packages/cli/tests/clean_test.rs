use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn clean_rejects_piped_confirmation_before_runtime_logging_or_config() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("cloud139rc.toml");
    fs::write(&config, b"[broken").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_cloud139"))
        .current_dir(dir.path())
        .env("TOKIO_WORKER_THREADS", "0")
        .args(["-v", "debug", "clean", "--log-file", "cloud139rc.toml/log"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(b"y\ny\ny\ny\n");
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with(concat!(
        "debug  命令启动 event=command_start command=clean version=v",
        env!("CARGO_PKG_VERSION"),
        "\n"
    )));
    assert!(stderr.contains("需要交互式终端"));
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read(&config).unwrap(), b"[broken");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn clean_explains_scope_and_rejects_implicit_deletion() {
    let dir = tempfile::tempdir().unwrap();
    for (args, code) in [
        (vec!["clean", "--help"], 0),
        (vec!["clean", "--yes"], 2),
        (vec!["clean", "--format", "json"], 2),
        (vec!["--config", "other.toml", "clean"], 2),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_cloud139"))
            .current_dir(dir.path())
            .env("TOKIO_WORKER_THREADS", "0")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code));
        if code == 0 {
            assert!(String::from_utf8_lossy(&output.stdout).contains("默认选择全部实例"));
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[test]
fn broken_default_config_points_to_recovery_without_modifying_it() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("cloud139rc.toml");
    fs::write(&config, b"[").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cloud139"))
        .current_dir(dir.path())
        .arg("quota")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("cloud139 clean"), "{text}");
    assert_eq!(fs::read(config).unwrap(), b"[");
}
