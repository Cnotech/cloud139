use super::{Queue, Step, Work, plan};
use crate::protocol::{Decision, Operation};
use anyhow::{Context, Result, ensure};
use cloud139::{Entry, EntryRef, PersonalDrive};
use rusqlite::params;
use std::collections::HashSet;

// 移动和改名保留对象 ID。保留两份时云端可以另取名称，不能直接返回预览路径。
pub(super) async fn relocated(drive: PersonalDrive<'_>, step: &Step) -> Result<String> {
    if step.op == Operation::Rename && step.decision == Decision::Apply {
        ensure!(
            plan::metadata(drive, &step.target)
                .await?
                .is_some_and(|entry| entry.id == step.source.id),
            "尚未确认云端实际落点"
        );
        return Ok(step.target.clone());
    }
    let path = drive.locate_entry(&step.source.id).await?;
    ensure!(
        path != step.source.path
            && plan::parent(&path) == plan::parent(&step.target)
            && (step.decision == Decision::KeepBoth || path == step.target),
        "尚未确认云端实际落点"
    );
    Ok(path)
}

async fn siblings(drive: PersonalDrive<'_>, step: &Step) -> Result<Vec<Entry>> {
    let directory = plan::parent(&step.target);
    let id = step.destination_id.as_deref().context("缺少目标目录标识")?;
    ensure!(
        plan::metadata(drive, directory)
            .await?
            .is_some_and(|entry| entry.is_folder() && entry.id == id),
        "复制目标目录已变化"
    );
    plan::list(drive, EntryRef::Id(id)).await
}

// 批量复制回执只证明源 ID 对应操作的结果。提交前保存同内容对象的 ID，供重启后核查。
pub(super) async fn before_copy(
    queue: &Queue,
    account: &str,
    drive: PersonalDrive<'_>,
    work: &Work,
) -> Result<()> {
    let step = &work.step;
    if step.decision != Decision::KeepBoth {
        return Ok(());
    }
    let source = plan::metadata(drive, &step.source.path)
        .await?
        .context("复制源已消失")?;
    ensure!(
        source.id == step.source.id && source.size.is_some(),
        "无法确认复制源身份和大小"
    );
    let hash = plan::sha(&source).context("缺少源摘要，无法确认同名副本，请更换目标")?;
    let ids: HashSet<_> = siblings(drive, step)
        .await?
        .into_iter()
        .filter(|e| e.size == source.size || e.name == step.source.name)
        .map(|e| e.id)
        .collect();
    let raw = serde_json::to_string(&(hash, ids))?;
    queue.store.write(|tx|{
        ensure!(tx.execute("UPDATE items SET copy_before=?4 WHERE account=?1 AND job=?2 AND id=?3 AND state='running' AND control='run'",
            params![account,work.job,work.id,raw])?==1,"复制已停止");
        Ok(())
    })
}

pub(super) async fn copied(
    queue: &Queue,
    account: &str,
    drive: PersonalDrive<'_>,
    work: &Work,
) -> Result<String> {
    let step = &work.step;
    if step.decision != Decision::KeepBoth {
        return Ok(step.target.clone());
    }
    let raw: String = queue.store.read(|db| {
        Ok(db.query_row(
            "SELECT copy_before FROM items WHERE account=?1 AND job=?2 AND id=?3",
            params![account, work.job, work.id],
            |row| row.get(0),
        )?)
    })?;
    let (hash, before): (String, HashSet<String>) = serde_json::from_str(&raw)?;
    let entries = siblings(drive, step).await?;
    let mut candidates = entries.iter().filter(|entry| {
        entry.is_file()
            && entry.id != step.source.id
            && !before.contains(&entry.id)
            && entry.size == step.source.size
            && plan::sha(entry).as_ref() == Some(&hash)
    });
    let found = candidates.next().context("尚未确认复制落点")?;
    ensure!(
        candidates.next().is_none() && entries.iter().filter(|e| e.name == found.name).count() == 1,
        "无法唯一定位新副本"
    );
    plan::name_ok(&found.name)?;
    Ok(plan::join(plan::parent(&step.target), &found.name))
}
