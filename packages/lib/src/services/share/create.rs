use super::*;
use crate::{
    EntryKind, EntryRef, client::api::personal::client::PersonalClient, models::entry::Target,
    services::entry::locate_targets,
};
pub(crate) struct Selection {
    pub name: String,
    pub ids: Vec<(EntryKind, String)>,
}

pub(crate) async fn select(
    listing: &PersonalClient<'_>,
    sources: &[EntryRef<'_>],
) -> Result<Selection, ClientError> {
    let invalid = || E::SelectionInvalid.error();
    let mut targets = sources
        .iter()
        .copied()
        .map(Target::non_root)
        .collect::<Result<Vec<_>, _>>()?;
    locate_targets(listing, &mut targets).await?;
    let paths = targets
        .into_iter()
        .map(Target::into_path)
        .collect::<Result<Vec<_>, _>>()?;
    let (base, name) = paths
        .first()
        .and_then(|(p, _)| p.rsplit_once('/'))
        .ok_or_else(invalid)?;
    if paths
        .iter()
        .any(|(p, _)| p.rsplit_once('/').map(|v| v.0) != Some(base))
    {
        return Err(invalid());
    }
    let parent = if base.is_empty() {
        "/".to_owned()
    } else {
        let parent = listing
            .resolve_path(base)
            .await?
            .filter(|p| p.is_folder())
            .ok_or_else(invalid)?;
        parent.file_id.ok_or_else(invalid)?
    };
    let mut children = HashMap::new();
    for e in listing.list_files(&parent).await? {
        if let Some(n) = e.name.clone() {
            children
                .entry(n)
                .and_modify(|v| *v = None)
                .or_insert(Some(e));
        }
    }
    let mut ids = vec![];
    let mut problems = vec![];
    for (path, expected) in &paths {
        let n = path.rsplit('/').next().ok_or_else(invalid)?;
        let Some(Some(item)) = children.remove(n) else {
            problems.push(path.as_str());
            continue;
        };
        let Some(id) = item
            .file_id
            .as_deref()
            .filter(|id| crate::protocol::is_non_root_file_id(id))
        else {
            problems.push(path);
            continue;
        };
        let kind = EntryKind::from(item.file_type.ok_or_else(invalid)?);
        let system = if kind == EntryKind::Folder && item.system_dir.is_none() {
            let detail = listing.detail_in(&parent, id).await?;
            if detail.name.as_deref() != Some(n) || detail.file_type != item.file_type {
                problems.push(path);
                continue;
            }
            detail.system_dir
        } else {
            item.system_dir
        };
        if item.parent_id.as_deref() != Some(&parent)
            || expected.as_deref().is_some_and(|s| s != id)
            || kind == EntryKind::Folder
                && (system != Some(false) || parent == "/" && matches!(n, "手机图片" | "AI空间"))
        {
            problems.push(path);
            continue;
        }
        ids.push((kind, id.to_owned()));
    }
    if !problems.is_empty() {
        return Err(invalid().context(format!("不可分享的条目：{}", problems.join("、"))));
    }
    if ids.iter().map(|(_, id)| id).collect::<HashSet<_>>().len() != ids.len() {
        return Err(invalid());
    }
    Ok(Selection {
        name: name.into(),
        ids,
    })
}

pub(crate) async fn create(
    api: &Api<'_>,
    domain: &str,
    selection: Selection,
    options: ShareOptions,
) -> Result<CreatedShare, ClientError> {
    let mut files = vec![];
    let mut folders = vec![];
    for (kind, id) in &selection.ids {
        match kind {
            EntryKind::File => files.push(id.as_str()),
            EntryKind::Folder => folders.push(id.as_str()),
        }
    }
    let r = api
        .create(domain, &selection.name, &files, &folders, options)
        .await?;
    let link = ShareLink {
        id: r.id.clone(),
        code: r.code.clone(),
    };
    let expected = selection.ids.into_iter().collect::<HashSet<_>>();
    let mut cause = None;
    for attempt in 0..3 {
        delay(attempt).await;
        match open::directory(api, &link, "root", "/", None).await {
            Ok(d)
                if d.items.len() == expected.len()
                    && d.items
                        .iter()
                        .all(|e| expected.contains(&(e.kind, e.id.0.clone()))) =>
            {
                let no_code = r.no_code.unwrap_or(options.no_code);
                return Ok(CreatedShare {
                    id: r.id,
                    url: r.url,
                    code: recipient_code(r.code, Some(no_code)),
                    no_code,
                    item_count: d.items.len(),
                    expires: options.expires,
                    expires_at: d.expires_at,
                });
            }
            Ok(_) => cause = None,
            Err(e) => cause = Some(e),
        }
    }
    Err(E::Unconfirmed.wrap(cause))
}
