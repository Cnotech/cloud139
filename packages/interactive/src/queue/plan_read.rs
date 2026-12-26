use anyhow::{Context, Result, ensure};
use cloud139::{ClientError, Entry, EntryRef, PersonalDrive};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::Path,
};
use unicode_normalization::UnicodeNormalization;

use crate::{cloud_read, protocol::Item};

pub(crate) fn name_ok(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0']),
        "名称无效"
    );
    Ok(())
}

pub(crate) fn local_name(name: &str) -> Result<()> {
    name_ok(name)?;
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    ensure!(
        !name.contains([':', '<', '>', '"', '|', '?', '*'])
            && !name.ends_with(['.', ' '])
            && !name.chars().any(char::is_control)
            && !matches!(stem.as_str(), "CON" | "AUX" | "PRN" | "NUL")
            && !(stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit()),
        "文件名无法安全映射到本地"
    );
    Ok(())
}

pub(crate) fn cloud_path(path: &str) -> Result<()> {
    ensure!(path.starts_with('/'), "请输入绝对云端路径");
    if path != "/" {
        for name in path[1..].split('/') {
            name_ok(name)?;
        }
    }
    Ok(())
}

pub(crate) fn join(parent: &str, name: &str) -> String {
    format!("{}/{}", parent.trim_end_matches('/'), name)
}

pub(crate) fn parent(path: &str) -> &str {
    path.rsplit_once('/')
        .map(|(prefix, _)| if prefix.is_empty() { "/" } else { prefix })
        .unwrap_or("/")
}

pub(crate) fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

pub(crate) fn item(path: String, entry: &Entry) -> Item {
    Item {
        id: entry.id.clone(),
        path,
        name: entry.name.clone(),
        dir: entry.is_folder(),
        size: entry.size,
        modified: entry.modified.map(|time| time.timestamp()),
        remaining_days: None,
    }
}

pub(crate) fn digest(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path).context("无法读取本地文件")?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hex::encode(hash.finalize()))
}

pub(crate) fn sha(entry: &Entry) -> Option<String> {
    entry
        .content_hash
        .as_ref()
        .filter(|digest| {
            digest.len() == 64
                && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
                && entry
                    .content_hash_algorithm
                    .as_deref()
                    .is_some_and(|algorithm| {
                        algorithm.eq_ignore_ascii_case("sha256")
                            || algorithm.eq_ignore_ascii_case("sha-256")
                    })
        })
        .map(|digest| digest.to_ascii_lowercase())
}

fn path_error(error: ClientError) -> anyhow::Error {
    anyhow::anyhow!(cloud_read::failure(&error).1)
}

pub(crate) async fn metadata(drive: PersonalDrive<'_>, path: &str) -> Result<Option<Entry>> {
    cloud_read::metadata(drive, path).await.map_err(path_error)
}

// 复用已经核实的父目录标识，避免从根目录重复查找，并确保查重与计划中的父目录一致。
pub(super) async fn check_new_directory(
    drive: PersonalDrive<'_>,
    parent_id: &str,
    name: &str,
) -> Result<()> {
    let mut pages = None;
    let mut page = 1;
    while let Some(result) = cloud_read::read_page(
        drive,
        EntryRef::Id(parent_id),
        &mut pages,
        "mkdir",
        page,
        Default::default(),
    )
    .await
    .map_err(path_error)?
    {
        ensure!(
            !result.items.iter().any(|item| item.name == name),
            "目标已存在"
        );
        page += 1;
    }
    Ok(())
}

// 仅在一次预览内共用分页。只保留需要的名称，搜索结果须读至末页以排除同名。
pub(super) async fn matching(
    drive: PersonalDrive<'_>,
    directory: EntryRef<'_>,
    names: &HashSet<&str>,
    unique: bool,
) -> Result<HashMap<String, Entry>> {
    let mut pages = None;
    let mut found = HashMap::new();
    let mut page = 1;
    while let Some(result) = cloud_read::read_page(
        drive,
        directory,
        &mut pages,
        "preview",
        page,
        Default::default(),
    )
    .await
    .map_err(path_error)?
    {
        for entry in result.items {
            if names.contains(entry.name.as_str()) {
                ensure!(
                    found.insert(entry.name.clone(), entry).is_none(),
                    "同名条目无法唯一定位"
                );
            }
        }
        if !result.has_more || (!unique && found.len() == names.len()) {
            break;
        }
        page += 1;
    }
    Ok(found)
}

pub(super) async fn preview_sources(
    drive: PersonalDrive<'_>,
    sources: &[Item],
) -> Result<HashMap<String, Entry>> {
    let mut groups = HashMap::<_, Vec<&Item>>::new();
    for source in sources {
        cloud_path(&source.path)?;
        ensure!(source.path != "/", "请选择根目录下的条目");
        groups.entry(parent(&source.path)).or_default().push(source);
    }
    let mut entries = HashMap::new();
    for (directory, group) in groups {
        let search = group.iter().any(|s| s.id.starts_with("search:"));
        let mut found = if group.len() == 1 && !search {
            let entry = metadata(drive, &group[0].path)
                .await?
                .context("云端源条目不存在")?;
            HashMap::from([(entry.name.clone(), entry)])
        } else {
            let names = group.iter().map(|s| leaf(&s.path)).collect();
            let result = matching(drive, EntryRef::Path(directory), &names, search).await;
            if search {
                result.context("搜索结果无法唯一定位或已变化，请进入所在目录刷新")?
            } else {
                result?
            }
        };
        for source in group {
            let entry = found.remove(leaf(&source.path)).context(if search {
                "搜索结果已不存在或重复，请刷新"
            } else {
                "云端源条目不存在或重复，请刷新"
            })?;
            if source.id.starts_with("search:") {
                ensure!(
                    entry.name == source.name
                        && entry.is_folder() == source.dir
                        && entry.size == source.size
                        && entry.modified.map(|t| t.timestamp()) == source.modified,
                    "搜索结果已变化，请刷新"
                );
            } else {
                ensure!(
                    source.id.is_empty() || source.id == entry.id,
                    "云端源标识已变化，请刷新"
                );
            }
            entries.insert(source.path.clone(), entry);
        }
    }
    Ok(entries)
}

pub(crate) async fn resolve(drive: PersonalDrive<'_>, source: &Item) -> Result<Item> {
    cloud_path(&source.path)?;
    let entry = if source.id.is_empty() {
        metadata(drive, &source.path)
            .await?
            .context("云端源条目不存在")?
    } else {
        let entry = metadata(drive, &source.path)
            .await?
            .context("云端源条目不存在")?;
        ensure!(entry.id == source.id, "云端源标识已变化，请刷新");
        entry
    };
    Ok(item(source.path.clone(), &entry))
}

pub(crate) async fn trash_entries(
    drive: PersonalDrive<'_>,
    sources: &[Item],
) -> Result<HashMap<String, Item>> {
    use cloud139::trash::TrashListOptions;
    let wanted: HashSet<_> = sources.iter().map(|source| source.id.as_str()).collect();
    ensure!(
        !wanted.is_empty() && wanted.len() == sources.len() && !wanted.contains(""),
        "回收站范围无效或重复"
    );
    let mut found = HashMap::with_capacity(wanted.len());
    let mut seen = HashSet::new();
    let mut options = TrashListOptions::default();
    loop {
        let page = drive
            .list_trash_with_options(options)
            .await
            .map_err(|_| anyhow::anyhow!("无法完整扫描回收站"))?;
        for entry in page.items {
            if wanted.contains(entry.id.as_str()) {
                ensure!(!found.contains_key(&entry.id), "回收站重复返回条目标识");
                found.insert(
                    entry.id.clone(),
                    Item {
                        id: entry.id,
                        name: entry.name,
                        path: String::new(),
                        dir: entry.kind == cloud139::EntryKind::Folder,
                        size: entry.size,
                        modified: entry.trashed_at.map(|time| time.timestamp()),
                        remaining_days: entry.remaining_days,
                    },
                );
            }
        }
        let Some(cursor) = page.next_cursor else {
            break;
        };
        ensure!(
            seen.len() < 10_000 && seen.insert(cursor.clone()),
            "回收站游标循环或超出扫描上限"
        );
        options = TrashListOptions::default().with_cursor(cursor);
    }
    Ok(found)
}

pub(crate) async fn list<'a>(
    drive: PersonalDrive<'_>,
    path: impl Into<cloud139::EntryRef<'a>> + Send,
) -> Result<Vec<Entry>> {
    let mut pages = drive
        .list_pages(path)
        .await
        .map_err(|_| anyhow::anyhow!("无法打开云端目录分页"))?;
    let mut entries = Vec::new();
    while let Some(page) = pages
        .next_page()
        .await
        .map_err(|_| anyhow::anyhow!("无法完整扫描云端目录"))?
    {
        entries.extend(page);
        ensure!(entries.len() <= 100_000, "云端目录超过扫描上限");
    }
    Ok(entries)
}

pub(crate) fn local_version(metadata: &std::fs::Metadata) -> Result<String> {
    Ok(cloud139::download::FileIdentity::from_metadata(metadata)?
        .as_str()
        .to_owned())
}

pub(crate) fn local_key(path: &str) -> String {
    path.nfc().flat_map(char::to_lowercase).nfc().collect()
}

pub(crate) fn check_space(root: &Path, mut bytes: impl Iterator<Item = u64>) -> Result<()> {
    let required = bytes.try_fold(0u64, |sum, bytes| {
        sum.checked_add(bytes).context("下载大小超出支持范围")
    })?;
    if required != 0 {
        let available = fs2::available_space(root).context("无法读取下载目标剩余空间")?;
        ensure!(required <= available, "下载目标可用空间不足");
    }
    Ok(())
}

pub(crate) fn check_downloads(steps: &[super::Step]) -> Result<()> {
    let mut files = steps
        .iter()
        .filter(|s| {
            matches!(s.op, crate::protocol::Operation::Download)
                && !s.source.dir
                && s.decision != crate::protocol::Decision::Skip
        })
        .peekable();
    if let Some(first) = files.peek() {
        let root = first.root_local.as_deref().context("下载目标缺少根目录")?;
        check_space(root, files.filter_map(|s| s.source.size))?;
    }
    Ok(())
}
