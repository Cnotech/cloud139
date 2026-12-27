//! 个人云内的批量复制和移动。
use super::{
    conflict::{ConflictPolicy, check_conflict},
    directory::require_directory,
    entry,
};
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::listing::PathLookupCache;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::{EntryRef, Target, check_id};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransferKind {
    Copy,
    Move,
}

fn check_destination(source: &str, target: &str) -> Result<(), ClientError> {
    if target == source || target.starts_with(&format!("{source}/")) {
        return Err(crate::error::invalid(format!(
            "不能将远程源路径 {source} 复制或移动到自身或子目录 {target}"
        )));
    }
    Ok(())
}

/// 向云端提交批量复制或移动任务。
///
/// `ConflictPolicy::AllowFileConflict` 允许在源和目标的同名条目都是文件时提交任务，涉及目录的同名冲突会报错。
/// 所有源条目均由云端确认完成后才返回成功。
pub(crate) async fn transfer(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    sources: &[EntryRef<'_>],
    target: EntryRef<'_>,
    policy: ConflictPolicy,
    kind: TransferKind,
) -> Result<(), ClientError> {
    if sources.is_empty() {
        return Err(ClientError::new(crate::ClientErrorDetail::NoSourceFiles));
    }
    let mut inputs = sources
        .iter()
        .copied()
        .map(Target::non_root)
        .collect::<Result<Vec<_>, _>>()?;
    inputs.push(Target::new(target)?);
    for t in &inputs {
        t.check_lookup(client.id_lookup_policy)?;
    }
    let listing = if inputs.iter().any(|t| matches!(t, Target::Id(_))) {
        let listing = PersonalClient::connect(config, client, ListingRetry::None).await?;
        entry::locate_targets(&listing, &mut inputs).await?;
        Some(listing)
    } else {
        None
    };
    let (target, expected_target) = inputs.pop().expect("已追加目标").into_path()?;
    let sources = inputs
        .into_iter()
        .map(Target::into_path)
        .collect::<Result<Vec<_>, _>>()?;
    for (source, _) in &sources {
        check_destination(source, &target)?;
    }
    let listing = match listing {
        Some(listing) => listing,
        None => PersonalClient::connect(config, client, ListingRetry::None).await?,
    };
    let mut cache = PathLookupCache::default();
    let mut paths = cache.lookup(&listing);
    let target_entry = paths
        .resolve_path(&target)
        .await
        .map_err(|err| err.with_remote_path("远程目标目录", &target))?;
    let target_id = require_directory(entry::resolved(target_entry)?, &target)?;
    check_id(expected_target.as_deref(), &target_id)?;
    let mut names = HashMap::new();
    let mut ids = Vec::new();
    for (source, expected) in &sources {
        let item = paths
            .resolve_path(source)
            .await
            .map_err(|err| err.with_remote_path("远程源路径", source))?;
        let entry = entry::resolved(item)?;
        check_id(expected.as_deref(), &entry.id)?;
        let (parent, name) = source.rsplit_once('/').ok_or(ClientError::new(
            crate::ClientErrorDetail::InvalidSourcePath,
        ))?;
        if let Some(first) = names.insert(name, source) {
            return Err(crate::error::invalid(format!(
                "多个源条目同名  ·  {first} 和 {source}"
            )));
        }
        if target_id == entry.id {
            return Err(crate::error::invalid("目标是源目录自身"));
        }
        let parent = if parent.is_empty() { "/" } else { parent };
        if kind == TransferKind::Move && parent == target {
            return Err(crate::error::invalid(format!(
                "远程源路径 {source} 已在目标目录 {target} 中"
            )));
        }
        if let Some(conflict) = paths
            .find_child(&target_id, name)
            .await
            .map_err(|err| err.with_remote_path("远程目标目录", &target))?
        {
            check_conflict(
                &target,
                name,
                entry.is_folder(),
                conflict.is_folder(),
                policy,
            )?;
        }
        ids.push(entry.id);
    }
    match kind {
        TransferKind::Copy => {
            listing.copy_files(&ids, &target_id).await?;
            crate::success!("复制完成");
        }
        TransferKind::Move => {
            listing.move_files(&ids, &target_id).await?;
            crate::success!("移动完成");
        }
    }
    Ok(())
}
