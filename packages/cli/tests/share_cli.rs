use std::process::Command;
fn command() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_cloud139"));
    c.args(["--config", "missing-share-config.toml", "share"]);
    c
}
#[test]
fn share_invalid_before_login_without_echo() {
    let url = "https://caiyun.139.com/w/i/PrivateSentinel";
    for args in [
        vec!["open", url, "--code", "xxYY", "--code-stdin"],
        vec!["open", url, "--code", "xxx"],
        vec!["open", url, "--path", "/.."],
        vec!["open", url, "--page", "0"],
        vec!["show", url],
        vec!["cancel", "PrivateSentinel"],
        vec!["cancel", "-y", "PrivateSentinel", "PrivateSentinel"],
        vec!["create", "/"],
        vec!["create", "/x", "/x"],
        vec!["create", "/x", "x/"],
        vec!["create", "/one/x", "/two/y"],
        vec!["create", "/x", "--expires", "3d"],
        vec!["ls", "--received"],
        vec!["ls", "-s", "101"],
    ] {
        let o = command().args(&args).output().unwrap();
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(o.stdout.is_empty());
        let e = String::from_utf8_lossy(&o.stderr);
        assert!(!e.contains("PrivateSentinel") && !e.contains("xxYY"), "{e}");
    }
}
#[test]
fn share_create_help_describes_no_code_and_default() {
    let output = command().args(["create", "--help"]).output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(
        help.contains("--no-code")
            && help.contains("无需提取码")
            && help.contains("默认需要提取码")
    );
}

#[test]
fn share_help_and_ndjson_preflight() {
    for sub in ["open", "ls", "show", "cancel"] {
        assert!(
            command()
                .args([sub, "--help"])
                .output()
                .unwrap()
                .status
                .success()
        )
    }
    let o = command()
        .args([
            "open",
            "https://caiyun.139.com/w/i/Test",
            "--code-stdin",
            "--format",
            "ndjson",
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    let events = String::from_utf8(o.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<serde_json::Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1]["error_code"], "invalid_arguments");
}
