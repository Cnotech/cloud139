#![allow(dead_code)]

mod config_test_extended {
    use cloud139::{Config, ConfigError};
    use tempfile::TempDir;

    fn create_temp_config_dir() -> TempDir {
        TempDir::new().unwrap()
    }

    #[test]
    fn test_config_default() {
        let config = Config::default();
        assert!(config.authorization.is_empty());
        assert!(config.account.is_empty());
        assert_eq!(config.storage_type, "personal_new");
        assert_eq!(config.custom_upload_part_size, 0);
        assert!(config.personal_cloud_host.is_none());
    }

    #[test]
    fn test_config_serialize() {
        let config = {
            let mut cfg = Config::default();
            cfg.authorization = "dGVzdA==".to_string();
            cfg.account = "test@139.com".to_string();
            cfg.storage_type = "personal_new".to_string();
            cfg.custom_upload_part_size = 0;
            cfg.personal_cloud_host = Some("https://test.com".to_string());
            cfg.refresh_token = None;
            cfg.token_expire_time = None;
            cfg
        };

        let toml_str = toml::to_string(&config).unwrap();
        assert!(toml_str.contains("test@139.com"));
        assert!(toml_str.contains("personal_new"));
    }

    #[test]
    fn test_config_deserialize() {
        let toml_str = r#"authorization = "dGVzdA=="
account = "test@139.com"
storage_type = "personal_new"
custom_upload_part_size = 0
use_large_thumbnail = false
personal_cloud_host = "https://test.com"
"#;

        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.account, "test@139.com");
        assert_eq!(config.storage_type, "personal_new");
    }

    #[test]
    fn test_config_deserialize_with_optional_fields() {
        let toml_str = r#"authorization = "dGVzdA=="
account = "test@139.com"
storage_type = "family"
custom_upload_part_size = 1048576
use_large_thumbnail = true
personal_cloud_host = "https://test.com"
refresh_token = "token123"
token_expire_time = 1234567890
"#;

        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.refresh_token, Some("token123".to_string()));
        assert_eq!(config.token_expire_time, Some(1234567890));
        assert!(
            !toml::to_string(&config)
                .unwrap()
                .contains("use_large_thumbnail")
        );
    }

    #[test]
    fn test_config_config_path() {
        let store = cloud139::ConfigStore::default();
        let path = &store.candidates()[0];
        let s = path.to_string_lossy();
        assert!(s.contains("cloud139rc.toml"));
    }

    #[test]
    fn test_config_load_not_found() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            Config::load_from_path(&dir.path().join("missing.toml")),
            Err(ConfigError::NotFound)
        ));
    }

    #[test]
    fn test_token_refresh_due_no_expiry() {
        let config = Config::default();
        assert!(config.is_token_refresh_due());
    }

    #[test]
    fn test_token_refresh_due_past() {
        let past = chrono::Utc::now().timestamp_millis() - 24 * 60 * 60 * 1000;
        let config = {
            let mut cfg = Config::default();
            cfg.token_expire_time = Some(past);
            cfg
        };
        assert!(config.is_token_refresh_due());
    }

    #[test]
    fn test_token_refresh_due_future() {
        let future = chrono::Utc::now().timestamp_millis() + 24 * 60 * 60 * 1000 * 30;
        let config = {
            let mut cfg = Config::default();
            cfg.token_expire_time = Some(future);
            cfg
        };
        assert!(!config.is_token_refresh_due());
    }

    #[test]
    fn test_token_refresh_due_near_expiry() {
        let near = chrono::Utc::now().timestamp_millis() + 3 * 24 * 60 * 60 * 1000;
        let config = {
            let mut cfg = Config::default();
            cfg.token_expire_time = Some(near);
            cfg
        };
        assert!(config.is_token_refresh_due());
    }

    #[test]
    fn test_config_debug() {
        let config = Config::default();
        let debug_str = format!("{:?}", config);
        assert!(!debug_str.is_empty());
    }

    #[test]
    fn test_config_clone() {
        let config = {
            let mut cfg = Config::default();
            cfg.account = "test@139.com".to_string();
            cfg.authorization = "dGVzdA==".to_string();
            cfg
        };

        let cloned = config.clone();
        assert_eq!(cloned.account, config.account);
        assert_eq!(cloned.authorization, config.authorization);
    }

    #[test]
    fn test_config_error_display_not_found() {
        let err = ConfigError::NotFound;
        assert_eq!(err.to_string(), "配置文件未找到");
    }

    #[test]
    fn test_config_error_display_io() {
        let err = ConfigError::Io(std::io::Error::new(std::io::ErrorKind::NotFound, "test"));
        assert!(err.to_string().contains("test"));
    }

    #[test]
    fn test_config_error_display_toml() {
        let err = Config::from_toml("invalid").unwrap_err();
        assert!(err.to_string().contains("TOML"));
    }

    #[test]
    fn test_config_error_debug() {
        let err = ConfigError::NotFound;
        let debug_str = format!("{:?}", err);
        assert!(!debug_str.is_empty());
    }

    #[test]
    fn test_config_error_from_io() {
        let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "test");
        let config_err: ConfigError = io_err.into();
        assert!(matches!(config_err, ConfigError::Io(_)));
    }

    #[test]
    fn test_config_error_from_toml() {
        let config_err = Config::from_toml("invalid").unwrap_err();
        assert!(matches!(config_err, ConfigError::TomlDe(_)));
    }
}
