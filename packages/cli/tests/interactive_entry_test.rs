use std::process::Command;

fn cloud139() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cloud139"))
}

#[test]
fn help_describes_interactive_entry() {
    let root = cloud139().arg("--help").output().unwrap();
    assert!(root.status.success());
    assert!(String::from_utf8_lossy(&root.stdout).contains("interactive"));

    let interactive = cloud139().args(["interactive", "--help"]).output().unwrap();
    assert!(interactive.status.success());
    let help = String::from_utf8_lossy(&interactive.stdout);
    for option in [
        "--server",
        "--connect",
        "--bind",
        "--port",
        "--token",
        "--format",
        "--config",
    ] {
        assert!(help.contains(option), "{help}");
    }
}

#[test]
fn zero_arguments_require_a_terminal_and_global_options_alone_require_a_command() {
    let dir = tempfile::tempdir().unwrap();
    let output = cloud139().current_dir(dir.path()).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("终端"));

    let output = cloud139()
        .current_dir(dir.path())
        .args(["--format", "text"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("均连接终端"));
    assert!(!dir.path().join("cloud139rc.toml").exists());
}

#[test]
fn invalid_interactive_options_produce_no_output_or_log() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("test.log");
    let config = dir.path().join("missing.toml");
    let config = config.to_str().unwrap();
    for args in [
        vec!["--format", "ndjson", "--server"],
        vec!["--format", "json", "--server"],
        vec!["--server", "--port", "0"],
        vec!["--server", "--token", ""],
        vec!["--port", "12345"],
        vec!["--bind", "127.0.0.1"],
        vec!["--token", "fixture"],
        vec!["--connect", "localhost:0", "--token", "fixture"],
        vec!["--connect", "localhost:12345"],
        vec![
            "--connect",
            "localhost:12345",
            "--token",
            "fixture",
            "--config",
            config,
        ],
        vec![
            "--connect",
            "localhost:12345",
            "--token",
            "fixture",
            "--server",
        ],
        vec![],
    ] {
        let output = cloud139()
            .current_dir(dir.path())
            .arg("interactive")
            .args(&args)
            .arg("--log-file")
            .arg(&log)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(!output.stderr.is_empty(), "{args:?}");
        assert!(!log.exists(), "{args:?}");
        assert!(!std::path::Path::new(config).exists(), "{args:?}");
    }
}

#[test]
fn parse_errors_never_report_the_supplied_connection_secret() {
    let secret = "sensitive-value";
    for args in [
        vec![
            "interactive",
            "--server",
            "--token",
            secret,
            "--port",
            "invalid",
        ],
        vec![
            "interactive",
            "--server",
            "--token=sensitive-value",
            "--bind",
            "invalid",
        ],
        vec!["interactive", "--server", "--tokne=sensitive-value"],
        vec!["interactive", "--server", "--token", secret, secret],
        vec!["interactive", "--server", "--token="],
        vec!["interactive", "--server", "--token"],
    ] {
        let output = cloud139().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&output.stderr).contains(secret));
    }
}
