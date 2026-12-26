use super::*;

#[test]
fn first_save_prefers_user_and_existing_local_has_priority() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("cloud139rc.toml");
    let user = dir.path().join("user/.config/cloud139/cloud139rc.toml");
    let make_store = || ConfigStore::from_paths(Ok(vec![local.clone(), user.clone()]), true);
    let config = expiring_config("fixture");
    assert_eq!(
        make_store().path().unwrap(),
        paths::normalize(&user).unwrap()
    );
    assert!(!user.parent().unwrap().exists());
    assert_eq!(
        make_store().overwrite(&config).unwrap(),
        paths::normalize(&user).unwrap()
    );
    assert_eq!(make_store().load().unwrap().account, "fixture");
    fs::write(&local, "损坏的配置[").unwrap();
    assert!(matches!(make_store().load(), Err(ConfigError::TomlDe(_))));
    assert_eq!(
        make_store().overwrite(&config).unwrap(),
        paths::normalize(&local).unwrap()
    );
}

#[test]
fn selected_path_stays_bound_after_removal_and_directory_changes() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("cloud139rc.toml");
    let user = dir.path().join("user/cloud139rc.toml");
    let store = ConfigStore::from_paths(Ok(vec![local.clone(), user.clone()]), true);
    assert!(matches!(store.load(), Err(ConfigError::NotFound)));
    assert!(!user.parent().unwrap().exists());
    ConfigStore::new(&local)
        .overwrite(&expiring_config("local"))
        .unwrap();
    assert_eq!(
        store.overwrite(&expiring_config("user")).unwrap(),
        paths::normalize(&user).unwrap()
    );
    fs::remove_file(&user).unwrap();
    assert!(matches!(store.load(), Err(ConfigError::NotFound)));
    assert_eq!(store.path().unwrap(), paths::normalize(&user).unwrap());
}

#[test]
fn unreadable_user_location_falls_back_only_for_new_config() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("cloud139rc.toml");
    let parent = dir.path().join("file");
    fs::write(&parent, "消费夹具").unwrap();
    let config = expiring_config("fixture");
    let store = ConfigStore::from_paths(
        Ok(vec![local.clone(), parent.join("cloud139rc.toml")]),
        true,
    );
    assert_eq!(
        store.overwrite(&config).unwrap(),
        paths::normalize(&local).unwrap()
    );
    assert_eq!(fs::read_to_string(&parent).unwrap(), "消费夹具");
}

#[test]
fn login_snapshot_checks_creation_removal_and_identical_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cloud139rc.toml");
    let store = ConfigStore::new(&path);
    let config = expiring_config("fixture");
    assert!(matches!(store.load(), Err(ConfigError::NotFound)));
    ConfigStore::new(&path).overwrite(&config).unwrap();
    assert!(matches!(store.create(&config), Err(ConfigError::Changed)));

    let snapshot = store.load_snapshot().unwrap();
    let replacement = dir.path().join("replacement.toml");
    fs::copy(&path, &replacement).unwrap();
    fs::rename(replacement, &path).unwrap();
    assert!(matches!(
        store.save_if_unchanged(&snapshot),
        Err(ConfigError::Changed)
    ));

    let snapshot = store.load_snapshot().unwrap();
    fs::remove_file(&path).unwrap();
    assert!(matches!(
        store.save_if_unchanged(&snapshot),
        Err(ConfigError::Changed)
    ));
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn directory_sync_error_keeps_first_save_at_the_published_path() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("cloud139rc.toml");
    let user = dir.path().join("user/cloud139rc.toml");
    let store = ConfigStore::from_paths(Ok(vec![local.clone(), user.clone()]), true);
    crate::config::file::fail_next_directory_sync_for_test();
    assert!(matches!(
        store.overwrite(&expiring_config("fixture")),
        Err(ConfigError::Io(_))
    ));
    assert_eq!(store.path().unwrap(), user.canonicalize().unwrap());
    assert_eq!(store.load().unwrap().account, "fixture");
    assert!(!local.exists());
}

#[test]
fn fresh_save_can_replace_a_config_with_invalid_encoding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cloud139rc.toml");
    fs::write(&path, [255]).unwrap();

    let error = ConfigStore::new(&path).load().unwrap_err();
    assert!(matches!(error, ConfigError::Io(error) if error.kind() == io::ErrorKind::InvalidData));
    ConfigStore::new(&path)
        .overwrite(&expiring_config("fixture"))
        .unwrap();
    assert_eq!(ConfigStore::new(&path).load().unwrap().account, "fixture");
}

#[test]
fn test_config_path_default() {
    let store = ConfigStore::default();
    let path = &store.candidates()[0];
    assert!(path.ends_with("cloud139rc.toml"));
}

#[test]
fn test_global_config_path_contains_config_dir() {
    let store = ConfigStore::default();
    let paths = store.candidates();
    if let Some(base) = directories::BaseDirs::new() {
        assert_eq!(
            paths[1],
            base.home_dir().join(".config/cloud139/cloud139rc.toml")
        );
    } else {
        assert_eq!(paths.len(), 1);
    }
}
