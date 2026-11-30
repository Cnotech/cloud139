use serde::Serialize;

/// 各命令共享的结构化操作结果。
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum OperationResult {
    Saved { config_path: String },
    Completed,
    Trashed { path: String },
    DirectoryReady { path: String },
    Accepted { target: String },
    Renamed { name: String },
}
