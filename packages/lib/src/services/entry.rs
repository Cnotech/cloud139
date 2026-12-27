//! 按路径复核预期标识。只读操作传入 ID 时复用详情查询结果。
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::{Entry, EntryKind, Target, ThumbnailMode, check_id};
use crate::models::list::PersonalEntry;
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

pub(super) fn resolved(item: Option<PersonalEntry>) -> Result<Entry, ClientError> {
    match item {
        Some(item) => Entry::from_personal(item, ThumbnailMode::None, None),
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
    if let Target::Id(id) = target {
        let (path, item) = listing.locate(&id).await?;
        let mut entry = resolved(Some(item))?;
        entry.path = Some(path.clone());
        return Ok(ResolvedEntry { path, entry });
    }
    let (path, expected) = target.into_path()?;
    let entry = resolve_path(listing, &path).await?;
    check_id(expected.as_deref(), &entry.id)?;
    Ok(ResolvedEntry { path, entry })
}

/// 写操作保留原 ID。反查只补全路径，调用方随后按路径复核身份。
pub(super) async fn locate_targets(
    listing: &PersonalClient<'_>,
    targets: &mut [Target],
) -> Result<(), ClientError> {
    let ids = targets
        .iter()
        .filter_map(|t| match t {
            Target::Id(id) => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let found = listing.locate_ids(ids).await?;
    for target in targets {
        if let Target::Id(id) = target {
            let (path, _) = found
                .get(id)
                .ok_or_else(|| ClientError::new(crate::ClientErrorDetail::FileNotFound))?;
            *target = Target::Located {
                path: path.clone(),
                id: std::mem::take(id),
            };
        }
    }
    Ok(())
}
