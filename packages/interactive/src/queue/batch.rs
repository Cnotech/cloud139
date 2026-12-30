use super::journal::{BatchItem, Event, Receipt, Step as Effect};
use anyhow::{Result, bail, ensure};
use cloud139::{ClientError, Cloud139};
use rusqlite::params;

use super::{
    Queue, Work, plan,
    record::{control, evidence, writable},
};

pub(super) async fn run_trash_group(queue: &Queue, account: &str, cloud: Cloud139, group: &[Work]) {
    let drive = cloud.personal();
    let sources: Vec<_> = group.iter().map(|work| work.step.source.clone()).collect();
    let ids: Vec<_> = sources.iter().map(|item| item.id.clone()).collect();
    let callback_queue = queue.clone();
    let callback_account = account.to_owned();
    let callback_group = group.to_vec();
    let purge = matches!(group[0].step.op, crate::protocol::Operation::Purge);
    let preflight = plan::trash_entries(drive, &sources).await;
    let complete = preflight.is_ok_and(|entries| {
        entries.len() == sources.len()
            && sources.iter().all(|source| {
                entries
                    .get(&source.id)
                    .is_some_and(|entry| entry.dir == source.dir)
            })
    });
    if complete {
        let managed = cloud.clone().with_managed_execution(move |event| {
            record_trash_group(
                &callback_queue,
                &callback_account,
                &callback_group,
                event.try_into()?,
            )
            .map_err(|_| {
                ClientError::new(cloud139::ClientErrorDetail::Other(
                    "批量请求未获许可或回执持久化失败".into(),
                ))
            })
        });
        let drive = managed.personal();
        let _ = if purge {
            drive.purge_from_trash(&ids).await
        } else {
            drive.restore_from_trash(&ids).await
        };
    }
    let mut finalized = Vec::new();
    for (index, work) in group.iter().enumerate() {
        let records = match evidence(queue, account, work) {
            Ok(records) => records,
            Err(_) => {
                // 证据读取失败时不能当作尚未提交，转入只读核查。
                finalized.push((work, "recheck", "无法读取写入证据，等待只读核查", None));
                continue;
            }
        };
        let result = records.last().and_then(|(_, receipts)| {
            receipts.iter().find_map(|receipt| match receipt {
                Receipt::BatchResults(results) => results.get(index),
                _ => None,
            })
        });
        let mut actual = None;
        let (state, detail) = match (result, records.is_empty()) {
            (Some(BatchItem::Done), _) => {
                if !purge {
                    actual = super::location::restored(queue, account, drive, &work.step).await;
                }
                if !purge && actual.is_none() {
                    ("done", "已还原，实际位置未知")
                } else {
                    ("done", "已确认批量操作结果")
                }
            }
            (Some(BatchItem::Failed), _) => ("failed", "云端确认该项失败"),
            (_, false) => ("recheck", "批量结果待只读核查"),
            (_, true) => match control(queue, account, work).as_deref() {
                Ok("pause") => ("paused", "已暂停"),
                Ok("cancel") => ("cancelled", "已取消"),
                _ if !queue.accepting(account) => ("waiting", "等待有效账号"),
                _ if complete => ("waiting", "等待重新派发"),
                _ => ("failed", "未能复核回收站范围，整批未提交"),
            },
        };
        finalized.push((work, state, detail, actual));
    }
    let _ = queue.store.write(|tx| {
        for (work, state, detail, actual) in finalized {
            tx.execute("UPDATE items SET state=?4,detail=?5,actual=?6,revision=revision+1 WHERE account=?1 AND job=?2 AND id=?3",
                params![account,work.job,work.id,state,detail,actual])?;
        }
        Ok(())
    });
}

fn record_trash_group(queue: &Queue, account: &str, group: &[Work], event: Event) -> Result<()> {
    match event {
        Event::Check => {
            for work in group { writable(queue, account, work)?; }
            Ok(())
        }
        Event::Intent(effect @ Effect::Batch { .. }) => {
            ensure!(queue.accepting(account), "当前账号不可写");
            let Effect::Batch { operation, sources, target } = &effect else { unreachable!() };
            ensure!(group.iter().all(|work|operation.matches(&work.step)), "回收站操作类型已变化");
            ensure!(target.is_none() && sources.iter().eq(group.iter().map(|work| &work.step.source.id)), "回收站批量范围已变化");
            let intent = super::journal::encode(&effect)?;
            queue.store.write(|tx| {
                for work in group {
                    let desired: String = tx.query_row("SELECT control FROM items WHERE account=?1 AND job=?2 AND id=?3",
                        params![account,work.job,work.id], |row| row.get(0))?;
                    ensure!(desired == "run", "回收站范围中的任务已停止");
                    tx.execute("INSERT INTO effects(account,job,item,attempt,sequence,intent) VALUES (?1,?2,?3,?4,1,?5)",
                        params![account,work.job,work.id,work.attempt,intent])?;
                }
                Ok(())
            })
        }
        Event::Intent(_) => bail!("无效的回收站执行步骤"),
        Event::Receipt(receipt) => queue.store.write(|tx| {
            for work in group {
                let prior: Option<String> = tx.query_row("SELECT receipt FROM effects WHERE account=?1 AND job=?2 AND item=?3 AND attempt=?4 AND sequence=1",
                    params![account,work.job,work.id,work.attempt], |row| row.get(0))?;
                let mut receipts: Vec<Receipt> = prior.map(|raw| super::journal::decode(&raw)).transpose()?.unwrap_or_default();
                receipts.push(receipt.clone());
                tx.execute("UPDATE effects SET receipt=?5 WHERE account=?1 AND job=?2 AND item=?3 AND attempt=?4 AND sequence=1",
                    params![account,work.job,work.id,work.attempt,super::journal::encode(&receipts)?])?;
            }
            Ok(())
        }),
    }
}
