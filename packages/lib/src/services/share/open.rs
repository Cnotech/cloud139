use super::*;
use crate::EntryKind;

pub(crate) async fn directory(
    api: &Api<'_>,
    link: &ShareLink,
    parent: &str,
    path: &str,
    range: Option<SharePage>,
) -> Result<SharedDirectory, ClientError> {
    let mut seen = HashSet::new();
    let mut cursors = HashSet::new();
    let mut items = vec![];
    loop {
        let offset = seen.len();
        let window = api
            .window(
                &link.id,
                link.code.as_deref().unwrap_or_default(),
                parent,
                path,
                offset + 1,
            )
            .await?;
        if window.cursor.is_some_and(|c| !cursors.insert(c)) {
            return Err(bad());
        }
        let last = window.items.len() < 200;
        for entry in window.items {
            if !seen.insert((entry.kind, entry.id.clone())) {
                return Err(bad());
            }
            if range.is_none_or(|r| (r.begin..=r.end).contains(&seen.len())) {
                items.push(entry)
            }
        }
        if last || range.is_some_and(|r| seen.len() >= r.end) {
            return Ok(SharedDirectory {
                name: window.title,
                permanent: window.permanent,
                expires_at: window.expires_at,
                path: path.into(),
                items,
                total: last.then_some(seen.len()),
            });
        }
    }
}
pub(crate) async fn open(
    api: &Api<'_>,
    link: &ShareLink,
    path: &str,
    range: SharePage,
) -> Result<SharedDirectory, ClientError> {
    validate_directory(path)?;
    api.general(&link.id).await?;
    let mut parent = String::from("root");
    let mut current = String::from("/");
    for part in path.split('/').filter(|s| !s.is_empty()) {
        let listing = directory(api, link, &parent, &current, None).await?;
        let mut found = listing.items.into_iter().filter(|v| v.name == part);
        let item = found.next().ok_or_else(|| E::PathNotFound.error())?;
        if found.next().is_some() {
            return Err(E::PathAmbiguous.error());
        }
        if item.kind != EntryKind::Folder {
            return Err(E::NotDirectory.error());
        }
        parent = item.id.0;
        current = item.path;
    }
    directory(api, link, &parent, &current, Some(range)).await
}
