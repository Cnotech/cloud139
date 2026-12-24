use cloud139::ConfigStore;
use std::path::Path;

pub(crate) fn store_for_path(path: Option<&Path>) -> ConfigStore {
    path.map_or_else(ConfigStore::default, ConfigStore::new)
}
