use anyhow::{Context, Result, ensure};
use cloud139::{Entry, PersonalDrive};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
};

use super::Step;
pub(crate) use super::plan_read::*;
use crate::{
    protocol::{Decision, Draft, Item, Operation, PlanRow},
    queue::Queue,
};

fn add(
    rows: &mut Vec<(PlanRow, Step)>,
    step: Step,
    decision: Decision,
    choices: Vec<Decision>,
    note: &str,
) -> Result<usize> {
    ensure!(rows.len() < 100_000, "扫描范围超过 100000 个条目");
    let index = rows.len();
    let row = PlanRow {
        source: step.source.clone(),
        target: step.target.clone(),
        note: note.into(),
        decision,
        choices,
    };
    rows.push((row, step));
    Ok(index)
}

pub(super) fn basic(op: Operation, source: Item, target: String, parent: Option<usize>) -> Step {
    Step {
        shared: false,
        op,
        source,
        target,
        parent,
        decision: Decision::Apply,
        hash: None,
        destination_id: None,
        existing_id: None,
        existing_hash: None,
        root_local: None,
        root_cloud: None,
        root_cloud_id: None,
        root_local_id: None,
        relative: None,
        local_check: None,
        verified: false,
        note: None,
    }
}

// 单项改名只允许改变末级名称。排队后由执行器核对源快照和实际写入的对象 ID。
pub(super) fn rename(source: &Item, name: &str) -> Result<Step> {
    cloud_path(&source.path)?;
    ensure!(
        source.path != "/"
            && source.name == leaf(&source.path)
            && !source.id.is_empty()
            && !source.id.starts_with("search:"),
        "请先选择可唯一定位的条目"
    );
    name_ok(name)?;
    ensure!(!name.chars().any(char::is_control), "名称无效");
    ensure!(source.name != name, "名称相同，无需重命名");
    let target = join(parent(&source.path), name);
    Ok(basic(Operation::Rename, source.clone(), target, None))
}

pub(crate) async fn build(
    queue: &Queue,
    drive: PersonalDrive<'_>,
    draft: &Draft,
) -> Result<Vec<(PlanRow, Step)>> {
    build_filtered(queue, drive, draft, None).await
}

pub(crate) async fn build_filtered(
    queue: &Queue,
    drive: PersonalDrive<'_>,
    draft: &Draft,
    scope: Option<&crate::sync::Scan<'_>>,
) -> Result<Vec<(PlanRow, Step)>> {
    build_with_access(queue, drive, draft, scope, None).await
}

pub(super) async fn build_with_access(
    queue: &Queue,
    drive: PersonalDrive<'_>,
    draft: &Draft,
    scope: Option<&crate::sync::Scan<'_>>,
    link: Option<&cloud139::share::ShareLink>,
) -> Result<Vec<(PlanRow, Step)>> {
    let guard = queue.guard();
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    match &draft.op {
        Operation::Mkdir => {
            cloud_path(&draft.target)?;
            ensure!(draft.target != "/", "根目录已存在");
            let parent_entry = metadata(drive, parent(&draft.target))
                .await?
                .context("上级目录不存在")?;
            ensure!(parent_entry.is_folder(), "上级路径不是目录");
            check_new_directory(drive, &parent_entry.id, leaf(&draft.target)).await?;
            let mut step = basic(
                draft.op.clone(),
                Item {
                    name: leaf(&draft.target).into(),
                    dir: true,
                    ..Item::default()
                },
                draft.target.clone(),
                None,
            );
            step.destination_id = Some(parent_entry.id);
            add(
                &mut rows,
                step,
                Decision::Apply,
                vec![Decision::Apply, Decision::Skip],
                "创建目录",
            )?;
        }
        Operation::Upload => {
            cloud_path(&draft.target)?;
            let destination = match scope {
                Some(scan) => scan.root.clone(),
                None => metadata(drive, &draft.target)
                    .await?
                    .context("云端目标目录不存在")?,
            };
            ensure!(destination.is_folder(), "目标路径不是目录");
            let mut work = VecDeque::new();
            let mut roots = HashSet::<PathBuf>::new();
            for source in &draft.sources {
                let selected = guard.check(Path::new(&source.path), true)?;
                ensure!(roots.insert(selected.clone()), "上传来源重复或互相包含");
                work.push_back((
                    selected,
                    draft.target.clone(),
                    None,
                    Some(destination.id.clone()),
                ));
            }
            ensure!(
                !roots.iter().any(|path| path
                    .ancestors()
                    .skip(1)
                    .any(|parent| roots.contains(parent))),
                "上传来源重复或互相包含"
            );
            // 广度优先队列中同一目录的子项连续，离开该目录即释放查重结果。
            let mut directories = HashSet::from([destination.id.clone()]);
            let mut current = String::new();
            let mut conflicts = Default::default();
            while let Some((local, remote, prerequisite, parent_id)) = work.pop_front() {
                if let Some(scan) = scope {
                    let relative = local
                        .strip_prefix(scan.local)?
                        .to_str()
                        .context("本地相对路径不可表示")?
                        .replace('\\', "/");
                    if scan.exclusions.matches(&relative) {
                        continue;
                    }
                }
                let before = std::fs::symlink_metadata(&local).context("无法读取本地来源")?;
                ensure!(!before.file_type().is_symlink(), "上传范围包含符号链接");
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        before.file_attributes() & 0x400 == 0,
                        "上传范围包含重解析点"
                    );
                }
                let resolved = guard.check(&local, true)?;
                ensure!(resolved == local, "上传路径在扫描期间已变化");
                let info = std::fs::symlink_metadata(&local).context("无法读取本地来源")?;
                ensure!(info.is_file() || info.is_dir(), "只支持普通文件或目录");
                let name = local
                    .file_name()
                    .and_then(|name| name.to_str())
                    .context("本地文件名无法无损表达")?;
                name_ok(name)?;
                let target = join(&remote, name);
                ensure!(seen.insert(target.clone()), "多个来源映射到相同的云端路径");
                let source = Item {
                    path: local.to_str().context("本地路径无法无损表达")?.into(),
                    name: name.into(),
                    dir: info.is_dir(),
                    size: info.is_file().then_some(info.len()),
                    modified: info
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64),
                    ..Item::default()
                };
                let mut step = basic(draft.op.clone(), source, target.clone(), prerequisite);
                step.destination_id = parent_id.clone();
                if info.is_file() {
                    let version = if let Some(scan) = scope {
                        let Some(v) = step.scan_file(&local, &info, scan.spec.stable_for).await?
                        else {
                            let reason = step.delay().unwrap().reason();
                            add(
                                &mut rows,
                                step,
                                Decision::Skip,
                                vec![Decision::Skip],
                                reason,
                            )?;
                            continue;
                        };
                        v
                    } else {
                        queue.versions.read(&local).await?
                    };
                    ensure!(
                        version.identity().as_str() == local_version(&info)?,
                        "上传来源在扫描期间已变化"
                    );
                    step.hash = Some(hex::encode(version.sha256()));
                }
                let existing = match parent_id {
                    None => None,
                    Some(id) => {
                        if current != remote {
                            let names = std::iter::once(name)
                                .chain(
                                    work.iter()
                                        .take_while(|(_, parent, _, _)| parent == &remote)
                                        .filter_map(|(path, _, _, _)| path.file_name()?.to_str()),
                                )
                                .collect();
                            conflicts = matching(
                                drive,
                                cloud139::EntryRef::Id(&id),
                                &names,
                                scope.is_some(),
                            )
                            .await?;
                            current.clone_from(&remote);
                        }
                        conflicts.remove(name)
                    }
                };
                let (decision, choices, note) = match &existing {
                    Some(entry) if info.is_dir() && entry.is_folder() => (
                        Decision::Skip,
                        vec![Decision::Apply, Decision::Skip],
                        "同名目录。应用将合并已扫描内容",
                    ),
                    Some(entry) if info.is_file() && entry.is_file() => (
                        Decision::Skip,
                        vec![
                            Decision::Skip,
                            Decision::KeepBoth,
                            Decision::Rename(String::new()),
                        ],
                        "同名文件",
                    ),
                    Some(_) => (Decision::Skip, vec![Decision::Skip], "目标类型冲突"),
                    None => (
                        Decision::Apply,
                        vec![Decision::Apply, Decision::Skip],
                        "新增",
                    ),
                };
                step.existing_hash = existing.as_ref().and_then(sha);
                step.existing_id = existing.as_ref().map(|entry| entry.id.clone());
                let directory_id = existing.filter(Entry::is_folder).map(|entry| entry.id);
                let child = add(&mut rows, step, decision, choices, note)?;
                if info.is_dir() {
                    if scope.is_some() {
                        ensure!(target.split('/').count() < 258, "同步目标目录嵌套过深");
                        if let Some(id) = &directory_id {
                            ensure!(directories.insert(id.clone()), "同步目标存在重复目录标识");
                        }
                    }
                    let mut children = std::fs::read_dir(local)?
                        .map(|entry| entry.map(|entry| entry.path()))
                        .collect::<std::io::Result<Vec<_>>>()?;
                    children.sort();
                    for path in children {
                        work.push_back((path, target.clone(), Some(child), directory_id.clone()));
                    }
                }
            }
        }
        Operation::Download => {
            // 同步先保护本地根，再逐项检查实际落点，跳过无关目标子树。
            let root = guard.check(Path::new(&draft.target), scope.is_some())?;
            ensure!(root.is_dir(), "本地目标目录不存在");
            let root_id = crate::sync::local_identity(&root)?;
            let mut work = VecDeque::new();
            let mut directories = HashSet::new();
            if let Some(scan) = scope {
                directories.insert(scan.root.id.clone());
            }
            let mut resolved = if let Some(link) = link {
                super::share::selected(drive, link, &draft.sources).await?
            } else if scope.is_none() {
                preview_sources(drive, &draft.sources).await?
            } else {
                Default::default()
            };
            for source in &draft.sources {
                cloud_path(&source.path)?;
                ensure!(source.path != "/", "请选择根目录下的条目");
                let entry = match scope {
                    Some(scan) => scan.entries.get(&source.path).cloned(),
                    None => resolved.remove(&source.path),
                }
                .context("云端源条目不存在")?;
                ensure!(
                    scope.is_none() || source.id.is_empty() || source.id == entry.id,
                    "云端源标识已变化，请刷新"
                );
                work.push_back((source.path.clone(), entry, root.clone(), None));
            }
            while let Some((path, entry, directory, prerequisite)) = work.pop_front() {
                if let Some(scan) = scope {
                    let relative = path
                        .strip_prefix(scan.spec.cloud.trim_end_matches('/'))
                        .context("源超出同步根边界")?
                        .trim_start_matches('/');
                    if scan.exclusions.matches(relative) {
                        continue;
                    }
                }
                let source = item(path, &entry);
                local_name(&source.name)?;
                let target = directory.join(&source.name);
                ensure!(
                    guard.check(&target, source.dir)? == target,
                    "下载路径包含链接或已变化"
                );
                let target_str = target.to_str().context("本地路径无法无损表达")?;
                ensure!(
                    seen.insert(local_key(target_str)),
                    "多个条目映射到相同的本地路径"
                );
                let mut step = basic(
                    draft.op.clone(),
                    source.clone(),
                    target_str.into(),
                    prerequisite,
                );
                step.shared = link.is_some();
                step.hash = sha(&entry);
                step.root_local = Some(root.clone());
                step.root_local_id = Some(root_id.clone());
                let existing = target.symlink_metadata();
                let (decision, choices, note) = match existing {
                    Ok(metadata)
                        if metadata.is_dir()
                            && source.dir
                            && !metadata.file_type().is_symlink() =>
                    {
                        step.existing_id = Some(crate::sync::local_identity(&target)?);
                        (
                            Decision::Apply,
                            vec![Decision::Apply, Decision::Skip],
                            "合并目录",
                        )
                    }
                    Ok(metadata) if metadata.is_file() && !source.dir => {
                        let version = if let Some(scan) = scope {
                            let Some(v) = step
                                .scan_file(&target, &metadata, scan.spec.stable_for)
                                .await?
                            else {
                                let reason = step.delay().unwrap().reason();
                                add(
                                    &mut rows,
                                    step,
                                    Decision::Skip,
                                    vec![Decision::Skip],
                                    reason,
                                )?;
                                continue;
                            };
                            v
                        } else {
                            queue.versions.read(&target).await?
                        };
                        ensure!(
                            version.identity().as_str() == local_version(&metadata)?,
                            "下载目标在扫描期间已变化"
                        );
                        step.existing_id = Some(version.identity().as_str().into());
                        step.existing_hash = Some(hex::encode(version.sha256()));
                        (
                            Decision::Skip,
                            vec![
                                Decision::Skip,
                                Decision::Rename(String::new()),
                                Decision::Overwrite,
                            ],
                            "目标已存在",
                        )
                    }
                    Ok(_) => (
                        Decision::Skip,
                        vec![Decision::Skip, Decision::Rename(String::new())],
                        "目标已存在",
                    ),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => (
                        Decision::Apply,
                        vec![Decision::Apply, Decision::Skip],
                        "新增",
                    ),
                    Err(error) => return Err(error.into()),
                };
                if source.dir && decision == Decision::Skip {
                    add(&mut rows, step, decision, vec![Decision::Skip], note)?;
                    continue;
                }
                let child = add(&mut rows, step, decision, choices, note)?;
                if source.dir {
                    ensure!(
                        directories.insert(source.id.clone()),
                        "云端源存在重复目录标识"
                    );
                    ensure!(source.path.split('/').count() < 258, "云端源目录嵌套过深");
                    let children = if let Some(link) = link {
                        super::share::children(drive, link, &source.path).await?
                    } else {
                        list(drive, cloud139::EntryRef::Id(&source.id)).await?
                    };
                    for entry in children {
                        name_ok(&entry.name)?;
                        work.push_back((
                            join(&source.path, &entry.name),
                            entry,
                            target.clone(),
                            Some(child),
                        ));
                    }
                }
            }
        }
        Operation::SaveShare => {
            let link = link.context("请重新打开分享链接")?;
            cloud_path(&draft.target)?;
            let folder = metadata(drive, &draft.target)
                .await?
                .filter(Entry::is_folder)
                .context("转存目录不可用")?;
            let selected = super::share::selected(drive, link, &draft.sources).await?;
            let names = selected.values().map(|e| e.name.as_str()).collect();
            let conflicts =
                matching(drive, cloud139::EntryRef::Id(&folder.id), &names, true).await?;
            ensure!(
                conflicts.is_empty(),
                "转存目录有同名条目，请更换目录或新建文件夹"
            );
            for source in &draft.sources {
                let mut step = basic(
                    Operation::SaveShare,
                    source.clone(),
                    join(&draft.target, &source.name),
                    None,
                );
                step.shared = true;
                step.hash = sha(&selected[&source.path]);
                step.destination_id = Some(folder.id.clone());
                add(
                    &mut rows,
                    step,
                    Decision::Apply,
                    vec![Decision::Apply],
                    "转存到我的云盘",
                )?;
            }
        }
        Operation::Sync(spec) => return Box::pin(crate::sync::prepare(queue, drive, spec)).await,
        Operation::Rename
        | Operation::Copy
        | Operation::Move
        | Operation::Remove
        | Operation::Restore
        | Operation::Purge => {
            let target = if matches!(draft.op, Operation::Copy | Operation::Move) {
                cloud_path(&draft.target)?;
                let folder = metadata(drive, &draft.target)
                    .await?
                    .context("云端目标目录不存在")?;
                ensure!(folder.is_folder(), "目标路径不是目录");
                Some(folder)
            } else {
                None
            };
            if matches!(draft.op, Operation::Rename) {
                name_ok(&draft.target)?;
                ensure!(draft.sources.len() == 1, "改名只支持一个条目");
            }
            let mut trash = if matches!(draft.op, Operation::Restore | Operation::Purge) {
                Some(trash_entries(drive, &draft.sources).await?)
            } else {
                None
            };
            let mut resolved = if trash.is_none() {
                preview_sources(drive, &draft.sources).await?
            } else {
                Default::default()
            };
            let conflicts = if let Some(folder) = &target {
                let names = resolved.values().map(|e| e.name.as_str()).collect();
                matching(drive, cloud139::EntryRef::Id(&folder.id), &names, false).await?
            } else {
                Default::default()
            };
            for source in &draft.sources {
                let source = if let Some(trash) = &mut trash {
                    trash.remove(&source.id).context("回收站条目已变化")?
                } else {
                    let entry = resolved.remove(&source.path).context("云端源条目不存在")?;
                    item(source.path.clone(), &entry)
                };
                ensure!(
                    source.path != "/" && seen.insert(source.id.clone()),
                    "范围包含根目录或重复条目"
                );
                let path = match draft.op {
                    Operation::Rename => join(parent(&source.path), &draft.target),
                    Operation::Copy | Operation::Move => join(&draft.target, &source.name),
                    _ => source.path.clone(),
                };
                let mut step = basic(draft.op.clone(), source, path, None);
                let mut choice = Decision::Apply;
                let mut choices = if draft.op == Operation::Purge {
                    vec![Decision::Apply]
                } else {
                    vec![Decision::Apply, Decision::Skip]
                };
                if matches!(
                    draft.op,
                    Operation::Rename | Operation::Copy | Operation::Move
                ) {
                    ensure!(
                        step.target != step.source.path
                            && !step.target.starts_with(&format!("{}/", step.source.path)),
                        "目标不能是源目录或其子目录"
                    );
                    let parent_id = match &target {
                        Some(folder) => folder.id.clone(),
                        None => {
                            metadata(drive, parent(&step.target))
                                .await?
                                .context("上级目录不存在")?
                                .id
                        }
                    };
                    step.destination_id = Some(parent_id);
                    let existing = if target.is_some() {
                        conflicts.get(&step.source.name).cloned()
                    } else {
                        metadata(drive, &step.target).await?
                    };
                    if let Some(existing) = existing {
                        choice = Decision::Skip;
                        choices = vec![Decision::Skip];
                        if !existing.is_folder() && !step.source.dir {
                            choices.push(Decision::KeepBoth);
                        }
                    }
                }
                let note = if matches!(draft.op, Operation::Purge) {
                    "永久删除，无法恢复"
                } else if step.source.dir && matches!(draft.op, Operation::Remove) {
                    "移入回收站，包含目录全部内容"
                } else {
                    "已核实范围"
                };
                add(&mut rows, step, choice, choices, note)?;
            }
        }
    }
    ensure!(!rows.is_empty(), "请选择至少一项");
    if matches!(draft.op, Operation::Download) {
        check_space(
            Path::new(&draft.target),
            rows.iter().filter_map(|(row, step)| {
                (row.decision == Decision::Apply && !step.source.dir)
                    .then_some(step.source.size)
                    .flatten()
            }),
        )?;
    }
    Ok(rows)
}
