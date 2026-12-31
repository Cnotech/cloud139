use super::journal::{Event, Receipt, Step as Effect};
use crate::store::InvalidRecord;
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};
use std::path::Path;

use super::{Queue, Work, plan};

type Evidence = (Effect, Vec<Receipt>);

pub(super) fn control(queue: &Queue, account: &str, work: &Work) -> Result<String> {
    queue.store.read(|conn| {
        Ok(conn.query_row(
            "SELECT control FROM items WHERE account=?1 AND job=?2 AND id=?3",
            params![account, work.job, work.id],
            |row| row.get(0),
        )?)
    })
}

pub(super) fn writable(queue: &Queue, account: &str, work: &Work) -> Result<()> {
    ensure!(queue.accepting(account), "当前账号不可写");
    ensure!(control(queue, account, work)? == "run", "任务已停止");
    Ok(())
}

pub(super) fn record(queue: &Queue, account: &str, work: &Work, event: Event) -> Result<()> {
    match event {
        Event::Check => writable(queue, account, work),
        Event::Intent(intent) => {
            writable(queue, account, work)?;
            match &intent {
                Effect::SaveShare=>ensure!(work.step.shared && work.step.op==crate::protocol::Operation::SaveShare,"转存范围已变化"),
                Effect::Upload { parent, name, sha256, .. } => {
                    let staged = work.step.decision == crate::protocol::Decision::Overwrite && name.starts_with(".cloud139-upload-");
                    ensure!(plan::leaf(&work.step.target) == name || staged, "上传落点已变化");
                    let expected_parent = work.step.destination_id.clone().or_else(|| {
                        let ordinal = work.step.parent?;
                        queue.store.read(|conn| Ok(conn.query_row(
                            "SELECT actual FROM items WHERE account=?1 AND job=?2 AND ordinal=?3 AND state='done'",
                            params![account,work.job,ordinal], |row| row.get::<_, Option<String>>(0)
                        ).optional()?.flatten())).ok().flatten()
                    });
                    ensure!(expected_parent.as_ref() == Some(parent), "上传父目录已变化");
                    ensure!(work.step.hash.as_ref().is_none_or(|expected| expected == sha256), "上传来源已变化");
                    queue.guard.check(Path::new(&work.step.source.path), false)?;
                }
                Effect::Publish { path, sha256, .. } => {
                    ensure!(path == Path::new(&work.step.target), "本地落点已变化");
                    ensure!(work.step.hash.as_ref().is_none_or(|expected| expected == sha256), "云端源摘要与下载内容不符");
                    ensure!(queue.guard.check(path, false)? == *path, "本地落点已变化");
                    if let Some(root) = &work.step.root_local {
                        ensure!(Some(crate::sync::local_identity(root)?) == work.step.root_local_id, "本地目标根身份已变化");
                    }
                }
                Effect::Mkdir { parent, name } => {
                    ensure!(plan::leaf(&work.step.target) == name, "目标名称已变化");
                    ensure!(work.step.destination_id.as_ref().is_none_or(|expected| expected == parent), "目标目录已变化");
                }
                Effect::Rename { id, name } => {
                    if work.step.decision == crate::protocol::Decision::Overwrite {
                        let old = work.step.existing_id.as_ref() == Some(id) && name.starts_with(".cloud139-backup-");
                        let uploaded = plan::leaf(&work.step.target) == name && evidence(queue, account, work)?.iter().any(|(_, receipts)| receipts.iter().any(|receipt| matches!(receipt, Receipt::Upload { id: candidate, .. } if candidate == id)));
                        ensure!(old || uploaded, "替换范围已变化");
                    } else {
                        ensure!(work.step.source.id == *id && plan::leaf(&work.step.target) == name, "改名范围已变化");
                    }
                }
                Effect::Batch { operation, sources, target } => {
                    ensure!(operation.matches(&work.step), "批量操作类型已变化");
                    ensure!(sources.len() == 1, "批量范围已变化");
                    if work.step.decision == crate::protocol::Decision::Overwrite {
                        ensure!(work.step.existing_id.as_ref() == sources.first() && target.is_none(), "备份范围已变化");
                    } else {
                        ensure!(sources[0] == work.step.source.id, "批量范围已变化");
                        ensure!(work.step.destination_id.as_ref().is_none_or(|expected| Some(expected) == target.as_ref()), "目标目录已变化");
                    }
                }
                Effect::CompleteUpload { .. } => {}
            }
            queue.store.write(|tx| {
                let desired: String = tx.query_row("SELECT control FROM items WHERE account=?1 AND job=?2 AND id=?3", params![account, work.job, work.id], |row| row.get(0))?;
                ensure!(desired == "run", "任务已停止");
                tx.execute("
                    INSERT INTO effects(account,job,item,attempt,sequence,intent)
                    VALUES (?1,?2,?3,?4,(SELECT COALESCE(MAX(sequence),0)+1 FROM effects WHERE account=?1 AND job=?2 AND item=?3 AND attempt=?4),?5)",
                    params![account, work.job, work.id, work.attempt, super::journal::encode(&intent)?])?;
                Ok(())
            })
        }
        Event::Receipt(receipt) => queue.store.write(|tx| {
            let (sequence, prior): (u64, Option<String>) = tx.query_row("
                SELECT sequence,receipt FROM effects WHERE account=?1 AND job=?2 AND item=?3 AND attempt=?4 ORDER BY sequence DESC LIMIT 1",
                params![account, work.job, work.id, work.attempt], |row| Ok((row.get(0)?, row.get(1)?)))?;
            let mut receipts: Vec<Receipt> = prior.map(|data| super::journal::decode(&data)).transpose()?.unwrap_or_default();
            receipts.push(receipt);
            tx.execute("UPDATE effects SET receipt=?6 WHERE account=?1 AND job=?2 AND item=?3 AND attempt=?4 AND sequence=?5",
                params![account, work.job, work.id, work.attempt, sequence, super::journal::encode(&receipts)?])?;
            Ok(())
        }),
    }
}

pub(super) fn evidence(queue: &Queue, account: &str, work: &Work) -> Result<Vec<Evidence>> {
    queue.store.read(|conn| {
        let mut query = conn.prepare("SELECT intent,receipt FROM effects WHERE account=?1 AND job=?2 AND item=?3 AND attempt=?4 ORDER BY sequence")?;
        let mut rows = query.query(params![account, work.job, work.id, work.attempt])?;
        let mut records = Vec::new();
        while let Some(row) = rows.next()? {
            let intent = super::journal::decode(row.get_ref(0)?.as_str().context(InvalidRecord::EVIDENCE)?)?;
            let raw = row.get_ref(1)?.as_str_or_null().context(InvalidRecord::EVIDENCE)?;
            let receipts = raw.map(super::journal::decode).transpose()?.unwrap_or_default();
            records.push((intent, receipts));
        }
        Ok(records)
    })
}
