use std::path::{Path, PathBuf};

const CONFIG_FILE: &str = "cloud139rc.toml";
const GLOBAL_CONFIG_SUBDIR: &str = "cloud139";

pub(super) fn local_config_path() -> PathBuf {
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(CONFIG_FILE)
}

pub(super) fn global_config_path() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|base| {
        base.home_dir()
            .join(".config")
            .join(GLOBAL_CONFIG_SUBDIR)
            .join(CONFIG_FILE)
    })
}

pub(crate) fn config_paths(override_path: Option<&Path>) -> Vec<PathBuf> {
    match override_path {
        Some(path) => vec![path.to_owned()],
        None => {
            let mut paths = vec![local_config_path()];
            paths.extend(global_config_path());
            paths
        }
    }
}
