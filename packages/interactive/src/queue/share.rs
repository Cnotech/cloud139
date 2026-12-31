//! 分享凭据只在预览和排队期间保存在服务内存，任务重启不得回退为个人云读取。
use super::{
    Queue, Step, Work,
    journal::{Event, Receipt, Step as Effect},
    plan,
    record::record,
    recover::Recovery,
};
use crate::protocol::{Item, share::item};
use anyhow::{Context, Result, ensure};
use cloud139::{
    Entry, PersonalDrive,
    share::{SaveStatus, ShareLink, SharePage, SharedEntry},
};
use std::collections::{HashMap, HashSet};

async fn read(drive: PersonalDrive<'_>, link: &ShareLink, path: &str) -> Result<Vec<SharedEntry>> {
    let mut result = vec![];
    let mut names = HashSet::new();
    let mut ids = HashSet::new();
    loop {
        let page = drive
            .open_share(link, path, SharePage::new(result.len() / 100 + 1, 100)?)
            .await?;
        let count = page.items.len();
        for entry in page.items {
            ensure!(
                names.insert(entry.name.clone()) && ids.insert(entry.fingerprint()),
                "分享内容重复或已变化，请重新打开核对"
            );
            result.push(entry);
        }
        ensure!(result.len() <= 100_000, "分享目录超过 100000 项");
        if let Some(total) = page.total {
            ensure!(result.len() <= total, "分享目录已变化，请重新打开核对");
            if result.len() == total {
                return Ok(result);
            }
        }
        ensure!(count == 100, "分享目录分页不完整");
    }
}
fn entry(v: SharedEntry) -> Entry {
    let mut e = Entry::new(format!("share:{}", v.fingerprint()), v.name, v.kind);
    e.path = Some(v.path);
    e.modified = v.modified_at;
    e.size = v.size;
    e.content_hash = v.sha256;
    e.content_hash_algorithm = e.content_hash.as_ref().map(|_| "sha256".into());
    e
}
pub(super) async fn children(
    drive: PersonalDrive<'_>,
    link: &ShareLink,
    path: &str,
) -> Result<Vec<Entry>> {
    Ok(read(drive, link, path)
        .await?
        .into_iter()
        .map(entry)
        .collect())
}
pub(super) async fn selected(
    drive: PersonalDrive<'_>,
    link: &ShareLink,
    sources: &[Item],
) -> Result<HashMap<String, Entry>> {
    let first = sources.first().context("请选择分享条目")?;
    let parent = plan::parent(&first.path);
    plan::cloud_path(parent)?;
    let mut list = read(drive, link, parent)
        .await?
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect::<HashMap<_, _>>();
    let mut found = HashMap::new();
    for source in sources {
        let v = list
            .remove(&source.path)
            .context("分享源不存在或重复，请重新打开")?;
        ensure!(&item(&v) == source, "分享内容已变化，请重新打开");
        found.insert(source.path.clone(), entry(v));
    }
    Ok(found)
}
pub(super) async fn resolve(
    queue: &Queue,
    account: &str,
    drive: PersonalDrive<'_>,
    work: &Work,
) -> Result<(ShareLink, SharedEntry)> {
    let link = {
        let runtime = queue
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("队列不可用"))?;
        ensure!(
            runtime.active_account.as_deref() == Some(account),
            "账号已变化"
        );
        runtime
            .shares
            .get(&work.job)
            .cloned()
            .context("分享授权已释放，请重新打开分享")?
    };
    let source = &work.step.source;
    let entry = read(drive, &link, plan::parent(&source.path))
        .await?
        .into_iter()
        .find(|e| e.path == source.path)
        .context("分享源已消失")?;
    ensure!(
        &item(&entry) == source && entry.sha256 == work.step.hash,
        "分享源已变化"
    );
    Ok((link, entry))
}
pub(super) async fn save(
    queue: &Queue,
    account: &str,
    drive: PersonalDrive<'_>,
    work: &Work,
    link: &ShareLink,
    source: &SharedEntry,
) -> Result<Option<String>> {
    let step = &work.step;
    let folder = plan::metadata(drive, plan::parent(&step.target))
        .await?
        .context("转存目录不存在")?;
    ensure!(
        folder.is_folder() && Some(&folder.id) == step.destination_id.as_ref(),
        "目标目录已变化"
    );
    let names = HashSet::from([source.name.as_str()]);
    ensure!(
        plan::matching(drive, cloud139::EntryRef::Id(&folder.id), &names, true)
            .await?
            .is_empty(),
        "目标已存在"
    );
    record(queue, account, work, Event::Intent(Effect::SaveShare))?;
    let task = drive.save_shared_entry(link, source, &folder).await?;
    record(
        queue,
        account,
        work,
        Event::Receipt(Receipt::Batch(task.clone())),
    )?;
    match verify(drive, step, &task).await? {
        Recovery::Done(path) => Ok(path),
        _ => anyhow::bail!("转存未确认"),
    }
}
pub(super) async fn verify(drive: PersonalDrive<'_>, step: &Step, task: &str) -> Result<Recovery> {
    let mut saved = None;
    for _ in 0..12 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if saved.is_none() {
            match drive.share_save_status(task).await? {
                SaveStatus::Pending => continue,
                SaveStatus::Failed => return Ok(Recovery::Failed),
                SaveStatus::Saved(id) => saved = Some(id),
                _ => return Ok(Recovery::Unknown),
            }
        }
        if let Some(v) = plan::metadata(drive, &step.target).await?
            && saved.as_ref() == Some(&v.id)
            && v.is_folder() == step.source.dir
            && (v.is_folder() || step.source.size.is_none() || v.size == step.source.size)
            && (step.hash.is_none() || step.hash == plan::sha(&v))
        {
            return Ok(Recovery::Done(Some(step.target.clone())));
        }
    }
    Ok(Recovery::Unknown)
}
