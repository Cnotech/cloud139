use cloud139::Config;
use cloud139::error::ConfigError;
use std::fs;

#[test]
fn config_debug_omits_sensitive_values_without_affecting_persistence() {
    let authorization = "example-access-token";
    let refresh_token = "example-refresh-token";
    let account = "example-account";
    let host = "https://cloud.example.invalid";
    let config = {
        let mut cfg = Config::default();
        cfg.authorization = authorization.into();
        cfg.refresh_token = Some(refresh_token.into());
        cfg.account = account.into();
        cfg.personal_cloud_host = Some(host.into());
        cfg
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

#[cfg(feature = "cli-support")]
#[test]
fn atomic_save_without_overwrite_keeps_existing_config() {
    use cloud139::config::cli_support::save_atomically;
    use std::io;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let original = {
        let mut cfg = Config::default();
        cfg.account = "original".into();
        cfg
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
    {
        let mut cfg = Config::default();
        cfg.account = "fixture".into();
        cfg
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

#[test]
fn parse_errors_omit_credentials_from_every_cause() {
    use std::error::Error;
    let text = "account = 'secret-account'\nauthorization = 'secret-access'\nrefresh_token = 'secret-refresh' garbage";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, text).unwrap();
    for err in [
        Config::from_toml(text).unwrap_err(),
        Config::load_from_path(&path).unwrap_err(),
    ] {
        assert!(
            matches!(&err, ConfigError::TomlDe(position) if position.line == Some(3) && position.column.is_some())
        );
        let mut cause = Some(&err as &dyn Error);
        while let Some(error) = cause {
            assert!(!format!("{error} {error:#?}").contains("secret-"));
            cause = error.source();
        }
    }
}
