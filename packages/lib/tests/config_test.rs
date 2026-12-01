use cloud139::config::{Config, save_atomically};
use cloud139::error::ConfigError;
use std::{fs, io};

#[test]
fn config_debug_omits_sensitive_values_without_affecting_persistence() {
    let authorization = "example-access-token";
    let refresh_token = "example-refresh-token";
    let account = "example-account";
    let host = "https://cloud.example.invalid";
    let config = Config {
        authorization: authorization.into(),
        refresh_token: Some(refresh_token.into()),
        account: account.into(),
        personal_cloud_host: Some(host.into()),
        ..Config::default()
    };

    for output in [format!("{config:?}"), format!("{config:#?}")] {
        for value in [authorization, refresh_token, account, host] {
            assert!(!output.contains(value));
        }
        assert!(output.contains("has_authorization: true"));
        assert!(output.contains("has_refresh_token: true"));
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    config.save_to(&path).unwrap();
    let loaded = Config::load_from_path(&path).unwrap();
    assert_eq!(loaded.authorization, authorization);
    assert_eq!(loaded.refresh_token.as_deref(), Some(refresh_token));
    assert_eq!(loaded.account, account);
    assert_eq!(loaded.personal_cloud_host.as_deref(), Some(host));
}

#[test]
fn atomic_save_without_overwrite_keeps_existing_config() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let original = Config {
        account: "original".into(),
        ..Default::default()
    };
    save_atomically(&original, &path, false).unwrap();

    let replacement = Config::default();
    assert!(matches!(
        save_atomically(&replacement, &path, false),
        Err(ConfigError::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists
    ));
    assert_eq!(Config::load_from_path(&path).unwrap().account, "original");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn config_candidates_skip_missing_paths_and_report_read_errors() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("missing.toml");
    let unreadable_as_config = temp.path().join("directory");
    let valid = temp.path().join("valid.toml");
    fs::create_dir(&unreadable_as_config).unwrap();
    Config {
        account: "fixture".into(),
        ..Config::default()
    }
    .save_to(&valid)
    .unwrap();

    let (config, path) = Config::load_from_candidates(&[missing.clone(), valid.clone()]).unwrap();
    assert_eq!(config.account, "fixture");
    assert_eq!(path, fs::canonicalize(&valid).unwrap());
    assert!(matches!(
        Config::load_from_candidates(&[missing, unreadable_as_config, valid]),
        Err(ConfigError::Io(_))
    ));
}
