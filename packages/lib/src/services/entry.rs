//! 路径和条目标识的解析。只有需要名称、类型或完整路径的操作才反查 ID。
use super::list::ThumbnailMode;
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::{Entry, EntryKind, Target, Thumbnails};
use crate::models::list::{PersonalEntry, parse_personal_time};
use crate::protocol;

pub(crate) async fn resolve_id(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    target: Target,
) -> Result<String, ClientError> {
    match target {
        Target::Id(id) => Ok(id),
        Target::Path(path) if path == "/" => Ok(path),
        Target::Path(path) => {
            let listing = PersonalClient::connect(config, http, ListingRetry::None).await?;
            Ok(resolve_path(&listing, &path).await?.id)
        }
    }
}

pub(super) fn root() -> Entry {
    Entry {
        id: protocol::ROOT_FILE_ID.into(),
        name: "/".into(),
        kind: EntryKind::Folder,
        size: None,
        modified: None,
        thumbnails: Thumbnails::default(),
        content_hash: None,
        content_hash_algorithm: None,
    }
}

pub(super) fn map_entry(item: PersonalEntry, mode: ThumbnailMode) -> Result<Entry, ClientError> {
    let kind = item
        .file_type
        .map(EntryKind::from)
        .ok_or_else(|| ClientError::api("云端条目缺少类型".into()))?;
    let id = item
        .file_id
        .filter(|id| protocol::is_non_root_file_id(id))
        .ok_or_else(|| ClientError::api("云端条目标识缺失或无效".into()))?;
    let thumbnails = if kind == EntryKind::File && mode != ThumbnailMode::None {
        Thumbnails::from_urls(
            item.thumbnail_urls.unwrap_or_default(),
            mode == ThumbnailMode::WithOriginal,
        )
    } else {
        Thumbnails::default()
    };
    Ok(Entry {
        id,
        kind,
        thumbnails,
        name: item.name.ok_or(ClientError::InvalidFilePath)?,
        size: item.size.and_then(|n| n.try_into().ok()),
        modified: item.updated_at.as_deref().and_then(parse_personal_time),
        content_hash: item.content_hash,
        content_hash_algorithm: item.content_hash_algorithm,
    })
}

pub(super) fn resolved(item: Option<PersonalEntry>) -> Result<Entry, ClientError> {
    match item {
        Some(item) => map_entry(item, ThumbnailMode::None),
        None => Ok(root()),
    }
}

pub(super) async fn resolve_path(
    listing: &PersonalClient<'_>,
    path: &str,
) -> Result<Entry, ClientError> {
    resolved(listing.resolve_path(path).await?)
}

/// 带有完整路径的云端条目。
#[derive(Debug)]
pub(crate) struct TreeEntry {
    pub path: String,
    pub entry: Entry,
}

pub(super) async fn resolve_entry(
    listing: &PersonalClient<'_>,
    target: Target,
) -> Result<TreeEntry, ClientError> {
    match target {
        Target::Path(path) => Ok(TreeEntry {
            entry: resolve_path(listing, &path).await?,
            path,
        }),
        Target::Id(id) => {
            let found = listing.locate(&id).await?;
            Ok(TreeEntry {
                path: found.path,
                entry: map_entry(found.item, ThumbnailMode::None)?,
            })
        }
    }
}
