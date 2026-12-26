//! 路径和条目标识的解析。只有需要名称、类型或完整路径的操作才反查 ID。
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::{Entry, EntryKind, Target, ThumbnailMode, Thumbnails};
use crate::models::list::{PersonalEntry, parse_personal_time};
use crate::protocol;

pub(crate) async fn metadata(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    target: Target,
) -> Result<Entry, ClientError> {
    if matches!(&target, Target::Path(path) if path == "/") {
        return Ok(root());
    }
    let listing = PersonalClient::connect(config, client, ListingRetry::None).await?;
    Ok(resolve_entry(&listing, target).await?.entry)
}

pub(crate) async fn resolve_id(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    target: Target,
) -> Result<String, ClientError> {
    match target {
        Target::Id(id) | Target::Located { id, .. } => Ok(id),
        Target::Path(path) if path == "/" => Ok(path),
        Target::Path(path) => {
            let listing = PersonalClient::connect(config, http, ListingRetry::None).await?;
            Ok(resolve_path(&listing, &path).await?.id)
        }
    }
}

pub(super) fn root() -> Entry {
    let mut entry = Entry::new(protocol::ROOT_FILE_ID, "/", EntryKind::Folder);
    entry.path = Some("/".into());
    entry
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
        path: None,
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
    let mut entry = resolved(listing.resolve_path(path).await?)?;
    entry.path = Some(path.to_owned());
    Ok(entry)
}

/// 带有完整路径的云端条目。
#[derive(Debug)]
pub(crate) struct ResolvedEntry {
    pub path: String,
    pub entry: Entry,
}

pub(crate) async fn resolve_entry(
    listing: &PersonalClient<'_>,
    target: Target,
) -> Result<ResolvedEntry, ClientError> {
    let (path, expected) = target.into_path()?;
    let entry = resolve_path(listing, &path).await?;
    check_id(expected.as_deref(), &entry.id)?;
    Ok(ResolvedEntry { path, entry })
}

pub(crate) fn check_id(expected: Option<&str>, actual: &str) -> Result<(), ClientError> {
    if expected.is_some_and(|id| id != actual) {
        return Err(crate::error::invalid("云端条目标识已变更"));
    }
    Ok(())
}
