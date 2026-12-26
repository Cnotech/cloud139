use cloud139::Config;
use cloud139::ConfigError;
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

#[test]
fn atomic_save_without_overwrite_keeps_existing_config() {
    use cloud139::ConfigStore;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let original = {
        let mut cfg = Config::default();
        cfg.account = "original".into();
        cfg
    };
    let waiting = ConfigStore::new(&path);
    assert!(matches!(waiting.load(), Err(ConfigError::NotFound)));
    ConfigStore::new(&path).overwrite(&original).unwrap();

    let replacement = Config::default();
    assert!(matches!(
        waiting.create(&replacement),
        Err(ConfigError::Changed)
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

#[test]
fn snapshots_reject_stale_and_cross_path_writes() {
    use cloud139::ConfigStore;
    let dir = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(dir.path().join("account.toml"));
    store.create(&Config::default()).unwrap();
    let old = store.load_snapshot().unwrap();
    let mut new = store.load_snapshot().unwrap();
    new.config.account = "new".into();
    store.save_if_unchanged(&new).unwrap();
    assert!(matches!(
        store.save_if_unchanged(&old),
        Err(ConfigError::Changed)
    ));
    assert_eq!(store.load().unwrap().account, "new");
    let other = ConfigStore::new(dir.path().join("other.toml"));
    assert!(matches!(
        other.save_if_unchanged(&store.load_snapshot().unwrap()),
        Err(ConfigError::Changed)
    ));
    assert!(!other.path().unwrap().exists());
}
