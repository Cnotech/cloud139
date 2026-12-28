use crate::{
    paths::Guard,
    protocol::{Event, Item, LocalFilter, View},
};
use anyhow::{Context, Result, ensure};
use cloud139::{
    ClientError, Cloud139, EntryKind, EntryRef, search::SearchOptions, trash::TrashListOptions,
};
use std::{collections::HashSet, time::UNIX_EPOCH};
use tokio::sync::mpsc;

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Directory {
    pub id: Option<String>,
    pub folders_only: bool,
    pub order: cloud139::list::ListOrder,
}

pub(super) struct PageRequest {
    pub page: u32,
    pub local_filter: Option<LocalFilter>,
}

pub(super) type Pages = mpsc::Receiver<PageRequest>;
pub(super) type Events = mpsc::Sender<Event>;

// 固定视图的排序与范围，只在读取页面时构造完整路径和详情。
#[derive(Clone)]
struct LocalName {
    name: String,
    dir: bool,
}

fn local(guard: &Guard, path: &str, folders_only: bool) -> Result<(String, Vec<LocalName>)> {
    let dir = if path.is_empty() {
        guard.home()?
    } else {
        path.into()
    };
    let dir = guard.check(&dir, false)?;
    let mut items = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if (!kind.is_dir() && (folders_only || !kind.is_file()))
            || guard.check(&path, false).is_err()
        {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        items.push(LocalName {
            name,
            dir: kind.is_dir(),
        });
    }
    items.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.cmp(&b.name)));
    Ok((
        dir.to_str().context("请使用可显示的目录路径")?.to_owned(),
        items,
    ))
}

fn local_page(guard: &Guard, dir: &str, names: &[LocalName]) -> Result<Vec<Item>> {
    names
        .iter()
        .map(|entry| {
            let path = std::path::Path::new(dir).join(&entry.name);
            ensure!(guard.check(&path, false)? == path, "本地路径已变化，请刷新");
            let meta = path.symlink_metadata()?;
            ensure!(
                if entry.dir {
                    meta.is_dir()
                } else {
                    meta.is_file()
                },
                "本地条目类型已变化，请刷新"
            );
            let path = path.to_str().context("路径无法显示")?;
            Ok(Item {
                id: path.into(),
                name: entry.name.clone(),
                path: path.into(),
                dir: entry.dir,
                size: meta.is_file().then_some(meta.len()),
                modified: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64),
                remaining_days: None,
            })
        })
        .collect()
}

// 页码只在整页成功后推进。每个视图由独立任务借用自己的账号客户端和游标。
pub(super) async fn serve(
    view: u64,
    query: View,
    directory: Directory,
    cloud: Cloud139,
    guard: Guard,
    mut rx: Pages,
    tx: Events,
) {
    let drive = cloud.personal();
    let mut last: Option<Event> = None;
    let mut pages = None;
    let mut trash = TrashListOptions::default();
    let mut seen = HashSet::new();
    let mut files = None;
    let mut filtered = None;
    let mut next = 1;
    let mut more = true;
    while let Some(PageRequest { page, local_filter }) = rx.recv().await {
        if let Some(filter) = local_filter {
            let reply = filter.view;
            let event =
                match filtered_page(&guard, files.as_ref(), &mut filtered, filter, page).await {
                    Ok(event) => event,
                    Err(e) => Event::PageError {
                        view: reply,
                        message: format!("读取失败，请重试。{e}"),
                    },
                };
            if tx.send(event).await.is_err() {
                return;
            }
            continue;
        }
        if page == next - 1
            && let Some(event) = &last
        {
            if tx.send(event.clone()).await.is_err() {
                return;
            }
            continue;
        }
        let result = async {
            ensure!(page == next && more && page < 1000000, "页码无效，请刷新");
            let (path, items, more, total) = match &query {
                View::Directory(path) => {
                    let target = match directory.id.as_deref() {
                        Some(id) if path != "/" && id != "/" && !id.starts_with("search:") => {
                            EntryRef::Id(id)
                        }
                        _ => EntryRef::Path(path),
                    };
                    let result = crate::cloud_read::read_page(
                        drive,
                        target,
                        &mut pages,
                        view,
                        page,
                        cloud139::list::ListPagesOptions::default()
                            .with_order(directory.order)
                            .with_folders_only(directory.folders_only),
                    )
                    .await?
                    .context("已经到达目录末尾")?;
                    let path = result.path.unwrap_or_else(|| path.clone());
                    let items = result
                        .items
                        .into_iter()
                        .map(|e| Item {
                            path: format!("{}/{}", path.trim_end_matches('/'), e.name),
                            dir: e.is_folder(),
                            id: e.id,
                            name: e.name,
                            size: e.size,
                            modified: e.modified.map(|t| t.timestamp()),
                            remaining_days: None,
                        })
                        .collect();
                    (path, items, result.has_more, None)
                }
                View::Search { path, keyword } => {
                    let options = SearchOptions::default().with_page(page.try_into()?);
                    let result = drive
                        .search_with_options(keyword, path.as_str(), options)
                        .await?;
                    let items = result
                        .items
                        .into_iter()
                        .enumerate()
                        .map(|(index, e)| Item {
                            id: format!("search:{view}:{page}:{index}"),
                            path: e.path,
                            dir: e.kind == EntryKind::Folder,
                            name: e.name,
                            size: e.size,
                            modified: e.modified.map(|t| t.timestamp()),
                            remaining_days: None,
                        })
                        .collect();
                    (
                        result.path,
                        items,
                        u64::from(page) * 100 < result.total,
                        Some(result.total),
                    )
                }
                View::Trash => {
                    let result = drive.list_trash_with_options(trash.clone()).await?;
                    if let Some(cursor) = &result.next_cursor {
                        ensure!(seen.insert(cursor.clone()), "回收站游标重复，请刷新");
                    }
                    trash.cursor = result.next_cursor;
                    let items = result
                        .items
                        .into_iter()
                        .map(|e| Item {
                            id: e.id,
                            path: e.name.clone(),
                            dir: e.kind == EntryKind::Folder,
                            name: e.name,
                            size: e.size,
                            modified: e.trashed_at.map(|t| t.timestamp()),
                            remaining_days: e.remaining_days,
                        })
                        .collect();
                    ("回收站".into(), items, trash.cursor.is_some(), None)
                }
                View::Local(path) => {
                    if files.is_none() {
                        let guard = guard.clone();
                        let path = path.clone();
                        files = Some(std::sync::Arc::new(
                            tokio::task::spawn_blocking(move || {
                                local(&guard, &path, directory.folders_only)
                            })
                            .await??,
                        ));
                    }
                    let (path, rows) = files.as_deref().unwrap();
                    let start = 100 * (page as usize - 1);
                    let end = (start + 100).min(rows.len());
                    let names = rows[start..end].to_vec();
                    let guard = guard.clone();
                    let dir = path.clone();
                    let items =
                        tokio::task::spawn_blocking(move || local_page(&guard, &dir, &names))
                            .await??;
                    (
                        path.clone(),
                        items,
                        end < rows.len(),
                        Some(rows.len() as u64),
                    )
                }
            };
            Ok::<_, anyhow::Error>(Event::Page {
                view,
                path,
                page,
                items,
                more,
                total,
            })
        }
        .await;
        let event = match result {
            Ok(event) => {
                if let Event::Page { more: m, .. } = &event {
                    more = *m;
                }
                last = Some(event.clone());
                next += 1;
                event
            }
            Err(e) => {
                let message = if let Some(error) = e.downcast_ref::<ClientError>() {
                    crate::cloud_read::failure(error).1.into()
                } else {
                    format!("读取失败，请重试或刷新。{e}")
                };
                Event::PageError { view, message }
            }
        };
        if tx.send(event).await.is_err() {
            return;
        }
    }
}

// 筛选只索引当前视图已核实的名称。保留原列表分页位置，换词时只替换这一份索引。
type LocalSnapshot = std::sync::Arc<(String, Vec<LocalName>)>;

struct Matches {
    filter: LocalFilter,
    indices: Vec<usize>,
}

async fn filtered_page(
    guard: &Guard,
    files: Option<&LocalSnapshot>,
    cached: &mut Option<Matches>,
    filter: LocalFilter,
    page: u32,
) -> Result<Event> {
    use crate::name_filter::{MAX_FILTER_CHARS, name_filter};
    let files = files.context("请先加载目录")?;
    ensure!(
        (1..1000000).contains(&page)
            && !filter.keyword.is_empty()
            && filter.keyword.chars().count() <= MAX_FILTER_CHARS,
        "过滤参数无效"
    );
    let view = filter.view;
    if cached
        .as_ref()
        .is_none_or(|m| m.filter.view != view || m.filter.keyword != filter.keyword)
    {
        ensure!(page == 1, "请重新过滤");
        let snapshot = files.clone();
        let indices = tokio::task::spawn_blocking(move || {
            let matches = name_filter(&filter.keyword);
            let indices = snapshot
                .1
                .iter()
                .enumerate()
                .filter_map(|(i, row)| matches(&row.name).then_some(i))
                .collect();
            Matches { filter, indices }
        })
        .await?;
        *cached = Some(indices);
    }
    let indices = &cached.as_ref().unwrap().indices;
    let start = 100 * (page as usize - 1);
    ensure!(start == 0 || start < indices.len(), "页码无效");
    let end = (start + 100).min(indices.len());
    let names: Vec<_> = indices[start..end]
        .iter()
        .map(|&i| files.1[i].clone())
        .collect();
    let guard = guard.clone();
    let dir = files.0.clone();
    let items = tokio::task::spawn_blocking(move || local_page(&guard, &dir, &names)).await??;
    Ok(Event::Page {
        view,
        path: files.0.clone(),
        page,
        items,
        more: end < indices.len(),
        total: Some(indices.len() as u64),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_hides_config_and_lists_directories_first() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        std::fs::create_dir(tmp.path().join("目录"))?;
        let secret = tmp.path().join("config");
        std::fs::write(&secret, "private")?;
        std::fs::write(tmp.path().join("a"), "hello")?;
        let guard = Guard::new(vec![secret])?;
        let (dir, rows) = local(&guard, tmp.path().to_str().unwrap(), false)?;
        assert_eq!(rows.len(), 2);
        let (_, folders) = local(&guard, &dir, true)?;
        assert_eq!(folders.len(), 1);
        assert!(folders[0].dir);
        assert!(rows[0].dir);
        assert_eq!(local_page(&guard, &dir, &rows)?[1].size, Some(5));
        std::fs::write(tmp.path().join("a"), "new")?;
        assert_eq!(local_page(&guard, &dir, &rows[1..])?[0].size, Some(3));
        std::fs::remove_file(tmp.path().join("a"))?;
        std::fs::create_dir(tmp.path().join("a"))?;
        assert!(local_page(&guard, &dir, &rows[1..]).is_err());
        Ok(())
    }
}
