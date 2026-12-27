use cloud139::{ClientError, Cloud139, Config};
use std::process::Command;

const EXPECTED: &str = "当前仅支持个人云";

#[test]
fn non_personal_configs_are_rejected_at_client_construction() {
    for storage in ["family", "group", "unknown", "personal", ""] {
        let profile = {
            let mut cfg = Config::default();
            cfg.storage_type = storage.into();
            cfg
        };
        assert!(matches!(
            Cloud139::new(profile),
            Err(ClientError {
                detail: cloud139::ClientErrorDetail::UnsupportedStorage,
                ..
            })
        ));
    }
}

#[test]
fn config_requires_an_explicit_storage_type() {
    let profile = r#"account = "test"
authorization = "test"
"#;

    assert!(toml::from_str::<Config>(profile).is_err());
}

#[test]
fn config_errors_are_reported_consistently_across_commands() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile.toml");
    for (contents, expected) in [
        (None, "未找到登录配置"),
        (Some("invalid TOML ["), "无法读取登录配置"),
    ] {
        if let Some(contents) = contents {
            std::fs::write(&profile, contents).unwrap();
        }
        for args in [&["ls"][..], &["quota"], &["sync", "local", "cloud:/"]] {
            let output = Command::new(env!("CARGO_BIN_EXE_cloud139"))
                .current_dir(dir.path())
                .arg("--config")
                .arg(&profile)
                .args(args)
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
            assert!(
                stderr.contains(expected) && stderr.contains(&*profile.to_string_lossy()),
                "{stderr}"
            );
            if contents.is_none() {
                assert!(
                    stderr.contains("提示  请检查 --config")
                        && stderr.contains("cloud139 login qrcode"),
                    "{stderr}"
                );
            } else {
                assert!(stderr.contains("请检查配置语法"), "{stderr}");
                assert!(!stderr.contains("login qrcode"), "{stderr}");
            }
        }
    }
}

#[test]
fn all_commands_reject_unsupported_profiles_before_renewal_or_io() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile.toml");
    for storage in ["family", "group", "unknown", "personal", ""] {
        std::fs::write(&profile, format!(
            "account = \"test\"\nauthorization = \"test\"\nrefresh_token = \"test\"\nstorage_type = \"{storage}\"\n"
        )).unwrap();
        for args in [
            &["ls"][..],
            &["quota"],
            &["search", "合同"],
            &["mkdir", "/folder"],
            &["upload", "missing"],
            &["download", "/file"],
            &["rm", "/file"],
            &["cp", "/source", "/target"],
            &["mv", "/source", "/target"],
            &["rename", "/source", "other"],
            &["sync", "missing", "cloud:/"],
            &["sync", "cloud:/", "missing", "--verify"],
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_cloud139"))
                .current_dir(dir.path())
                .arg("--config")
                .arg(&profile)
                .args(args)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(1), "{args:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(EXPECTED),
                "{args:?}"
            );
        }
        assert!(
            std::fs::read_to_string(&profile)
                .unwrap()
                .contains("refresh_token = \"test\"")
        );
    }
}

#[test]
fn invalid_command_arguments_are_rejected_before_token_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile.toml");
    {
        let mut cfg = Config::default();
        cfg.token_expire_time = Some(0);
        cfg
    }
    .save_to(&profile)
    .unwrap();

    for (args, exit_code, expected) in [
        (
            &["sync", "cloud:/", "local", "--verify"][..],
            2,
            "--verify 要求目标路径以 cloud: 开头",
        ),
        (
            &["sync", "local", "cloud:/", "--verify", "-j", "2"],
            2,
            "--verify 只允许 -j 1",
        ),
        (
            &["sync", "local", "cloud:/", "--exclude", "["],
            2,
            "无效 exclude glob",
        ),
        (
            &["sync", "local", "cloud:/invalid?"],
            2,
            "非法或不安全的名称",
        ),
        (&["rm", "/file/.."], 1, "不能操作根目录"),
        (
            &["download", "--get-url", "--overwrite", "/a"],
            2,
            "--get-url",
        ),
        (&["download", "--get-url", "-r", "/dir"], 2, "--get-url"),
        (&["download", "--get-url", "/a", "out"], 2, "--get-url"),
        (&["download", "--get-url", "/a/.."], 1, "不能操作根目录"),
        (&["download", "--get-url", "/bad?"], 1, "非法或不安全的名称"),
        (&["ls", "/docs", "-p", "0"], 2, "必须大于 0"),
        (&["ls", "-s", "0"], 2, "必须大于 0"),
        (&["search", "  "], 2, "关键词不能为空"),
        (&["search", "abc", "-s", "101"], 2, "不能超过 100"),
        (&["search", "abc", "-p", "0"], 2, "必须大于 0"),
        (&["search", "abc", "-p", "2147483647"], 2, "分页范围过大"),
        (&["search", "abc", "/bad?"], 2, "非法或不安全的名称"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_cloud139"))
            .current_dir(dir.path())
            .arg("--config")
            .arg(&profile)
            .args(args)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(exit_code), "{stdout}\n{stderr}");
        assert!(stderr.contains(expected), "{stderr}");
        assert!(!stderr.contains("[y/N]"), "{stderr}");
        // 配置已过期且缺少 refresh token，误触发续期会先打印告警。
        assert!(!stdout.contains("自动续期"), "{stdout}");
        assert!(!stderr.contains("自动续期"), "{stderr}");
    }
}
