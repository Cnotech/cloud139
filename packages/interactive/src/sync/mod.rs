use anyhow::{Context, Result, ensure};
use cloud139::{Entry, EntryRef, PersonalDrive};
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::{
    paths::Guard,
    protocol::{Decision, Draft, Item, Operation, PlanRow, RuleSpec},
    queue::{Queue, Step, plan},
    store::Store,
};

pub(crate) mod trace;
use trace::{SyncPhase, trace_sync};
mod baseline;
mod scheduler;

pub(crate) use baseline::{confirmation, save_baseline};
pub(crate) use scheduler::{control, insert, rules, tick};

pub(crate) fn validate(store: &Store, account: &str, spec: &RuleSpec) -> Result<()> {
    store.read(|conn| validate_tx(conn, account, spec))
}

pub(crate) fn validate_tx(conn: &Connection, account: &str, spec: &RuleSpec) -> Result<()> {
    ensure!(!spec.name.trim().is_empty(), "同步规则需要名称");
    ensure!(spec.interval_minutes > 0, "间隔必须大于零");
    ensure!(
        Path::new(&spec.local).is_absolute(),
        "选择服务主机上的绝对路径"
    );
    plan::cloud_path(&spec.cloud)?;
    ensure!(
        spec.excludes.len() <= 100
            && spec.excludes.iter().all(|pattern| !pattern.is_empty()
                && pattern.len() <= 256
                && !pattern.split('/').any(|segment| segment == "..")),
        "排除规则无效"
    );
    let local = Path::new(&spec.local)
        .canonicalize()
        .context("同步本地根不可用")?;
    let mut definitions: Vec<_> = rules(conn, account)?
        .into_iter()
        .map(|rule| {
            let root = Path::new(&rule.spec.local)
                .canonicalize()
                .unwrap_or_else(|_| PathBuf::from(&rule.spec.local));
            (rule.spec, root)
        })
        .collect();
    for (other, other_local) in &definitions {
        let overlaps = spec.upload == other.upload
            && if spec.upload {
                within(&spec.cloud, &other.cloud) || within(&other.cloud, &spec.cloud)
            } else {
                overlap_local(&local, other_local)
            };
        ensure!(!overlaps, "同步目标与规则「{}」重叠", other.name);
    }
    let candidate = definitions.len();
    definitions.push((spec.clone(), local));
    let outgoing = |index: usize| -> Vec<usize> {
        let (from, from_local) = &definitions[index];
        definitions
            .iter()
            .enumerate()
            .filter_map(|(next, (to, to_local))| {
                if from.upload == to.upload {
                    return None;
                }
                let connected = if from.upload {
                    within(&from.cloud, &to.cloud) || within(&to.cloud, &from.cloud)
                } else {
                    overlap_local(from_local, to_local)
                };
                connected.then_some(next)
            })
            .collect()
    };
    let mut pending = outgoing(candidate);
    let mut visited = std::collections::HashSet::new();
    while let Some(rule) = pending.pop() {
        if visited.insert(rule) {
            let next = outgoing(rule);
            ensure!(
                !next.contains(&candidate),
                "同步规则与「{}」形成循环",
                definitions[rule].0.name
            );
            pending.extend(next);
        }
    }
    Ok(())
}

fn overlap_local(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    {
        let left = plan::local_key(&left.to_string_lossy().replace('\\', "/"));
        let right = plan::local_key(&right.to_string_lossy().replace('\\', "/"));
        within(&left, &right) || within(&right, &left)
    }
    #[cfg(not(windows))]
    {
        left.starts_with(right) || right.starts_with(left)
    }
}

fn within(path: &str, root: &str) -> bool {
    root == "/"
        || path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub(crate) fn local_identity(path: &Path) -> Result<String> {
    let metadata = path.symlink_metadata().context("无法读取同步本地根")?;
    ensure!(
        metadata.is_dir() && !metadata.file_type().is_symlink(),
        "同步本地根必须是普通目录"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("{}:{}", metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
        };
        let handle = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let mut information = BY_HANDLE_FILE_INFORMATION::default();
        let status =
            unsafe { GetFileInformationByHandle(handle.as_raw_handle().cast(), &mut information) };
        ensure!(status != 0, "无法读取本地同步目录的文件系统身份");
        Ok(format!(
            "{}:{}:{}",
            information.dwVolumeSerialNumber, information.nFileIndexHigh, information.nFileIndexLow
        ))
    }
    #[cfg(not(any(unix, windows)))]
    Ok(format!(
        "{:?}",
        metadata.created().context("无法读取本地根身份")?
    ))
}

fn wildcard(pattern: &str, path: &str) -> bool {
    let input: Vec<char> = path.chars().collect();
    let mut previous = vec![false; input.len() + 1];
    previous[0] = true;
    for pattern in pattern.chars() {
        let mut next = vec![false; input.len() + 1];
        next[0] = pattern == '*' && previous[0];
        for (index, character) in input.iter().enumerate() {
            next[index + 1] = match pattern {
                '*' => previous[index + 1] || next[index],
                '?' => *character != '/' && previous[index],
                other => *character == other && previous[index],
            };
        }
        previous = next;
    }
    previous[input.len()]
}

pub(crate) fn excluded(patterns: &[String], relative: &str) -> bool {
    relative
        .split('/')
        .any(|name| name.starts_with(".cloud139-upload-") || name.starts_with(".cloud139-backup-"))
        || patterns.iter().any(|pattern| {
            wildcard(pattern, relative)
                || (!pattern.contains('/')
                    && relative.split('/').any(|part| wildcard(pattern, part)))
                || relative
                    .match_indices('/')
                    .any(|(index, _)| wildcard(pattern, &relative[..index]))
        })
}

// 只在本次预览内复用，不能作为执行或写入基线的证据。
pub(crate) struct Scan<'a> {
    pub local: &'a Path,
    pub spec: &'a RuleSpec,
    pub root: Entry,
    pub entries: HashMap<String, Entry>,
}

pub(crate) async fn prepare(
    queue: &Queue,
    drive: PersonalDrive<'_>,
    spec: &RuleSpec,
) -> Result<Vec<(PlanRow, Step)>> {
    trace_sync(
        SyncPhase::Scan,
        spec.upload,
        prepare_plan(queue, drive, spec),
    )
    .await
}

async fn prepare_plan(
    queue: &Queue,
    drive: PersonalDrive<'_>,
    spec: &RuleSpec,
) -> Result<Vec<(PlanRow, Step)>> {
    let guard = queue.guard();
    let local = guard.check(Path::new(&spec.local), true)?;
    let local_id = local_identity(&local)?;
    let cloud = plan::metadata(drive, &spec.cloud)
        .await?
        .context("同步云端根不存在")?;
    ensure!(cloud.is_folder(), "同步云端根不是目录");
    let local_text = local.to_str().context("无法无损表示本地根路径")?;
    let mut scan = Scan {
        local: &local,
        spec,
        root: cloud,
        entries: HashMap::new(),
    };
    scan_destination(guard, drive, &mut scan).await?;
    let sources = if spec.upload {
        std::fs::read_dir(&local)?
            .map(|entry| {
                let entry = entry?;
                let path = entry.path();
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("本地条目名称不可表示"))?;
                Ok(Item {
                    path: path.to_str().context("本地路径不可表示")?.into(),
                    name,
                    ..Item::default()
                })
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        let mut sources = Vec::new();
        for entry in plan::list(drive, EntryRef::Id(&scan.root.id)).await? {
            plan::name_ok(&entry.name)?;
            let path = plan::join(&spec.cloud, &entry.name);
            sources.push(plan::item(path.clone(), &entry));
            ensure!(
                scan.entries.insert(path, entry).is_none(),
                "云端源存在同名条目"
            );
        }
        sources
    };
    let sources: Vec<_> = sources
        .into_iter()
        .filter(|entry| !excluded(&spec.excludes, &entry.name))
        .collect();
    let target = if spec.upload {
        spec.cloud.as_str()
    } else {
        local_text
    };
    let operation = if spec.upload {
        Operation::Upload
    } else {
        Operation::Download
    };
    let mut rows = if sources.is_empty() {
        // 空扫描仍保留根证据，首次确认时可保存和调度规则。
        let source = Item {
            name: spec.name.clone(),
            dir: true,
            ..Item::default()
        };
        let step = Step {
            op: operation.clone(),
            source: source.clone(),
            target: target.into(),
            parent: None,
            decision: Decision::Skip,
            hash: None,
            destination_id: None,
            existing_id: None,
            existing_hash: None,
            root_local: None,
            root_cloud: None,
            root_cloud_id: None,
            root_local_id: None,
            relative: Some(String::new()),
            verified: false,
            note: None,
        };
        vec![(
            PlanRow {
                source,
                target: target.into(),
                note: "源目录没有待传输条目".into(),
                decision: Decision::Skip,
                choices: vec![Decision::Skip],
            },
            step,
        )]
    } else {
        plan::build_filtered(
            queue,
            drive,
            &Draft {
                op: operation,
                sources,
                target: target.into(),
            },
            Some(&scan),
        )
        .await?
    };
    for (row, step) in &mut rows {
        let relative = if step.source.path.is_empty() {
            String::new()
        } else if spec.upload {
            Path::new(&step.source.path)
                .strip_prefix(&local)?
                .to_str()
                .context("本地相对路径不可表示")?
                .replace('\\', "/")
        } else {
            step.source
                .path
                .strip_prefix(spec.cloud.trim_end_matches('/'))
                .context("云端源范围已变化")?
                .trim_start_matches('/')
                .into()
        };
        step.root_local = Some(local.clone());
        step.root_local_id = Some(local_id.clone());
        step.root_cloud = Some(spec.cloud.clone());
        step.root_cloud_id = Some(scan.root.id.clone());
        step.relative = Some(relative.clone());
        if excluded(&spec.excludes, &relative) {
            row.decision = Decision::Skip;
            row.choices = vec![Decision::Skip];
            row.note = "排除项".into();
        } else if step.source.dir
            && spec.upload
            && step.existing_id.is_some()
            && row.choices.contains(&Decision::Apply)
        {
            row.decision = Decision::Apply;
            row.note = "目标目录身份已核实".into();
        } else if !step.source.dir && row.decision == Decision::Skip {
            if step.hash.is_some() && step.hash == step.existing_hash {
                row.note = "两端 SHA-256 一致".into();
                row.choices = vec![Decision::Skip];
                step.verified = true;
            } else {
                row.note = "目标已存在，证据不足或内容不同，请确认处理方式".into();
                if step.existing_id.is_some()
                    && step.existing_hash.is_some()
                    && step.hash.is_some()
                    && !row.choices.contains(&Decision::Overwrite)
                {
                    row.choices.push(Decision::Overwrite);
                }
            }
        }
    }
    Ok(rows)
}

pub(crate) async fn check_roots(
    guard: &Guard,
    drive: PersonalDrive<'_>,
    step: &Step,
) -> Result<()> {
    let root = step.root_local.as_deref().context("缺少本地根")?;
    ensure!(
        guard.check(root, true)? == root && Some(local_identity(root)?) == step.root_local_id,
        "同步本地根身份已变化"
    );
    let path = step.root_cloud.as_deref().context("缺少云端根")?;
    let entry = plan::metadata(drive, path)
        .await?
        .context("同步云端根已消失")?;
    ensure!(
        entry.is_folder() && Some(entry.id) == step.root_cloud_id,
        "同步云端根身份已变化"
    );
    Ok(())
}

async fn scan_destination(
    guard: &Guard,
    drive: PersonalDrive<'_>,
    scan: &mut Scan<'_>,
) -> Result<()> {
    let spec = scan.spec;
    let root = scan.local;
    let mut count = 0;
    if spec.upload {
        let mut pending = vec![(scan.root.id.clone(), String::new(), 0)];
        let mut directories = HashSet::from([scan.root.id.clone()]);
        while let Some((id, prefix, depth)) = pending.pop() {
            ensure!(depth < 256, "同步目标目录嵌套过深");
            for entry in plan::list(drive, EntryRef::Id(&id)).await? {
                plan::name_ok(&entry.name)?;
                let relative = if prefix.is_empty() {
                    entry.name.clone()
                } else {
                    format!("{prefix}/{}", entry.name)
                };
                if excluded(&spec.excludes, &relative) {
                    continue;
                }
                count += 1;
                ensure!(count <= 100_000, "同步目标超过扫描上限");
                let path = plan::join(&spec.cloud, &relative);
                if entry.is_folder() {
                    ensure!(
                        directories.insert(entry.id.clone()),
                        "同步目标存在重复目录标识"
                    );
                    pending.push((entry.id.clone(), relative, depth + 1));
                }
                ensure!(
                    scan.entries.insert(path, entry).is_none(),
                    "云端目标存在同名条目"
                );
            }
        }
    } else {
        let guard = guard.clone();
        let excludes = spec.excludes.clone();
        let root = root.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut pending = vec![(root.clone(), 0)];
            while let Some((path, depth)) = pending.pop() {
                ensure!(depth < 256, "同步目标目录嵌套过深");
                for entry in std::fs::read_dir(path)? {
                    let entry = entry?;
                    let path = entry.path();
                    let relative = path
                        .strip_prefix(&root)?
                        .to_str()
                        .context("本地相对路径无法表示")?
                        .replace('\\', "/");
                    if excluded(&excludes, &relative) {
                        continue;
                    }
                    count += 1;
                    ensure!(count <= 100_000, "同步目标超过扫描上限");
                    ensure!(guard.check(&path, true)? == path, "同步目标目录包含链接");
                    if entry.file_type()?.is_dir() {
                        pending.push((path, depth + 1));
                    }
                }
            }
            Ok::<_, anyhow::Error>(())
        })
        .await??;
    }
    Ok(())
}
