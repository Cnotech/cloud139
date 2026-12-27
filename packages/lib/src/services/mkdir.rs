//! 创建云端目录。

use super::directory as dirs;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::utils::remote_path;

/// 创建目录时如何处理父目录和已存在的目标目录。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MkdirMode {
    /// 父目录必须已存在，且目标目录必须尚未创建。
    Single,
    /// 补齐缺失的父目录，目标目录已存在时也视为成功。
    Parents,
}

/// 返回本次是否创建了目标目录。同名文件会导致创建失败。
pub(crate) async fn mkdir(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    path: &str,
    mode: MkdirMode,
) -> Result<bool, ClientError> {
    let parents = mode == MkdirMode::Parents;
    let path = remote_path::normalize(path)?;
    if path == "/" {
        return if parents {
            Ok(false)
        } else {
            Err(ClientError::new(
                crate::ClientErrorDetail::CannotOperateOnRoot,
            ))
        };
    }
    let listing = PersonalClient::connect(config, client, ListingRetry::None).await?;
    let (directory, _) = dirs::ensure_personal_dir(&listing, &path, parents).await?;
    Ok(directory.created)
}
