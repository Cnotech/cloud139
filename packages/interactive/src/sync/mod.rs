use anyhow::{Context, Result, ensure};
use cloud139::{Entry, EntryRef, PersonalDrive};
use rusqlite::Connection;
use std::collections::HashMap;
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
pub(crate) mod stability;

// 统计与规则异常列表必须使用完全相同的可操作范围。
pub(crate) const ISSUE_SQL: &str = "(i.tracking=1 OR i.state='unknown') AND
 (i.state IN ('failed','unknown','blocked') OR (i.state='deferred' AND i.checks>=3) OR (i.state='skipped' AND
 (i.detail LIKE '目标端已变化%' OR i.detail LIKE '目标已存在%')))";

pub(crate) use baseline::{confirmation, save_baseline};
pub(crate) use scheduler::{control, edit, insert, rules, tick};

pub(crate) fn validate(store: &Store, account: &str, spec: &RuleSpec) -> Result<()> {
    store.read(|conn| validate_tx(conn, account, spec))
}

pub(crate) fn validate_tx(conn: &Connection, account: &str, spec: &RuleSpec) -> Result<()> {
    validate_scope(conn, account, spec, None)
}

pub(crate) fn validate_scope(
    conn: &Connection,
    account: &str,
    spec: &RuleSpec,
    editing: Option<&str>,
) -> Result<()> {
    ensure!(!spec.name.trim().is_empty(), "同步规则需要名称");
    ensure!(spec.interval_minutes > 0, "间隔必须大于零");
    ensure!(
        Path::new(&spec.local).is_absolute(),
        "选择服务主机上的绝对路径"
    );
    plan::cloud_path(&spec.cloud)?;
    Exclusions::new(&spec.excludes)?;
    let local = Path::new(&spec.local)
        .canonicalize()
        .context("同步本地根不可用")?;
    let mut definitions: Vec<_> = rules(conn, account)?
        .into_iter()
        .filter(|rule| Some(rule.id.as_str()) != editing)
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

// 预设独立于自定义项，规则定义沿用字符串列表，扫描时只编译一次。
pub(crate) const MAC: &str = "system:macOS";
pub(crate) const WINDOWS: &str = "system:Windows";
pub(crate) const REGEX: &str = "regex:";

pub(crate) struct Exclusions {
    mac: bool,
    windows: bool,
    patterns: Vec<String>,
    regex: regex::RegexSet,
}
impl Exclusions {
    pub(crate) fn new(items: &[String]) -> Result<Self> {
        ensure!(items.len() <= 102, "排除项过多");
        let mut patterns = Vec::new();
        let mut expressions = Vec::new();
        for item in items {
            ensure!(
                !item.is_empty() && item.len() <= 256,
                "排除项需为 1 到 256 字节"
            );
            match item.as_str() {
                MAC | WINDOWS => (),
                value if value.starts_with(REGEX) => {
                    let expr = &value[REGEX.len()..];
                    ensure!(!expr.is_empty(), "请输入正则表达式");
                    expressions.push(expr);
                }
                value => {
                    ensure!(
                        !value.split('/').any(|part| part == ".."),
                        "排除规则不能包含上级目录"
                    );
                    patterns.push(item.clone());
                }
            }
        }
        ensure!(
            patterns.len() + expressions.len() <= 100,
            "最多添加 100 条自定义规则"
        );
        Ok(Self {
            mac: items.iter().any(|p| p == MAC),
            windows: items.iter().any(|p| p == WINDOWS),
            patterns,
            regex: regex::RegexSet::new(expressions).context("正则表达式无效或过于复杂")?,
        })
    }
    pub(crate) fn matches(&self, relative: &str) -> bool {
        relative.split('/').any(|name| {
            name.starts_with(".cloud139-upload-")
                || name.starts_with(".cloud139-backup-")
                || self.mac
                    && (name.starts_with("._")
                        || matches!(
                            name,
                            ".DS_Store" | ".Spotlight-V100" | ".Trashes" | ".fseventsd"
                        ))
                || self.windows
                    && [
                        "Thumbs.db",
                        "desktop.ini",
                        "$RECYCLE.BIN",
                        "System Volume Information",
                    ]
                    .iter()
                    .any(|n| name.eq_ignore_ascii_case(n))
        }) || self.regex.is_match(relative)
            || relative
                .match_indices('/')
                .any(|(i, _)| self.regex.is_match(&relative[..i]))
            || self.patterns.iter().any(|pattern| {
                wildcard(pattern, relative)
                    || (!pattern.contains('/')
                        && relative.split('/').any(|part| wildcard(pattern, part)))
                    || relative
                        .match_indices('/')
                        .any(|(index, _)| wildcard(pattern, &relative[..index]))
            })
    }
}

#[test]
fn system_and_custom_exclusions_are_independent() {
    let rules = Exclusions::new(&[
        MAC.into(),
        WINDOWS.into(),
        "*.bak".into(),
        "regex:(?i)^a/[^/]+[.]tmp$".into(),
    ])
    .unwrap();
    for path in [
        "a/.DS_Store",
        "._照片",
        "x/.Trashes/a",
        "a/Desktop.INI",
        "thumbs.db",
        "x/a.bak",
        "a/b.TMP",
    ] {
        assert!(rules.matches(path), "{path}");
    }
    for path in [
        ".git/config",
        "a/b/c.tmp",
        "desktop.ini.txt",
        "node_modules/a",
    ] {
        assert!(!rules.matches(path));
    }
    assert!(!Exclusions::new(&[]).unwrap().matches(".DS_Store"));
    assert!(Exclusions::new(&["regex:[".into()]).is_err());
}

// 只在本次预览内复用，不能作为执行或写入基线的证据。
pub(crate) struct Scan<'a> {
    pub local: &'a Path,
    pub spec: &'a RuleSpec,
    pub exclusions: Exclusions,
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
        exclusions: Exclusions::new(&spec.excludes)?,
        root: cloud,
        entries: HashMap::new(),
    };
    // 按来源构建计划，目标只核对与来源对应的路径。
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
        .filter(|entry| !scan.exclusions.matches(&entry.name))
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
            shared: false,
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
            local_check: None,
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
        if step.delay().is_some() {
            continue;
        }
        if scan.exclusions.matches(&relative) {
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
