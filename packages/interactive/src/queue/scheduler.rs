use crate::{protocol::Operation, store::now};
use anyhow::Result;
use cloud139::Cloud139;
use rusqlite::{Transaction, params};
use std::sync::{Arc, atomic::Ordering};

use super::{Progress, Queue, Work, batch, execute, plan};

impl Queue {
    pub(crate) async fn tick(&self, account: &str, cloud: Cloud139) -> Result<()> {
        crate::store::blocking(|| self.dispatch(account, &cloud))?;
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("任务队列不可用"))?;
        if runtime
            .scan
            .as_ref()
            .is_some_and(|scan| !scan.is_finished())
            || self.stopping.load(Ordering::Acquire)
        {
            return Ok(());
        }
        let scan = self.clone();
        let account = account.to_owned();
        runtime.scan = Some(tokio::spawn(async move {
            let _ = crate::sync::tick(&scan, &account, cloud).await;
        }));
        Ok(())
    }

    fn dispatch(&self, account: &str, cloud: &Cloud139) -> Result<()> {
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("任务队列不可用"))?;
        if self.stopping.load(Ordering::Acquire) {
            return Ok(());
        }
        while let Some(result) = runtime.jobs.try_join_next() {
            result?;
        }
        while let Some(result) = runtime.background.try_join_next() {
            result?;
        }
        runtime.active_account = Some(account.into());
        let limit = usize::from(self.store.parallelism()?);
        let work = self.store.write(|tx| {
            sweep(tx, account)?;
            // 独立派发一组文件管理操作，传输名额占满时也能执行。
            let mut slots = limit.saturating_sub(runtime.jobs.len());
            let mut can_run_background = runtime.background.is_empty();
            if slots == 0 && (!can_run_background || !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM items WHERE account=?1 AND state IN ('waiting','recheck')
                 AND job IN (SELECT id FROM jobs WHERE account=?1 AND background=1))", [account], |row| row.get::<_, bool>(0))?) {
                return Ok(Vec::new());
            }
            let mut entries = works(tx, account)?;
            let mut held: Vec<_> = entries.iter().filter(|work| matches!(work.state.as_str(), "unknown" | "running" | "checking" | "recheck")).cloned().collect();
            let local_holds = foreign_local_holds(tx, account)?;
            let mut running_sync = held.iter().any(|work| work.state == "running" && work.rule.is_some());
            entries.retain(|work| matches!(work.state.as_str(), "waiting" | "recheck"));
            let mut chosen = Vec::new();
            while slots > 0 || can_run_background {
                let prefer_sync = if limit == 1 { !runtime.last_sync } else { !running_sync };
                let eligible = |work: &Work| {
                    if work.background {
                        if !can_run_background { return false; }
                    } else if slots == 0 { return false; }
                    if work.state == "recheck" { return true; }
                    let local_conflict = matches!(work.step.op, Operation::Download)
                        && local_holds.iter().any(|target| local_overlap(target, &work.step.target));
                    !local_conflict && !held.iter().any(|other| conflict(work, other))
                };
                let index = entries.iter().position(|work| eligible(work) && work.rule.is_some() == prefer_sync)
                    .or_else(|| entries.iter().position(eligible));
                let Some(index) = index else { break; };
                let leader = entries.remove(index);
                let mut group = vec![leader.clone()];
                if leader.state == "waiting" && matches!(leader.step.op, Operation::Restore | Operation::Purge) {
                    let mut index = 0;
                    while group.len() < 100 && index < entries.len() {
                        let candidate = &entries[index];
                        if candidate.state == "waiting" && candidate.job == leader.job && candidate.step.op == leader.step.op && eligible(candidate) {
                            group.push(entries.remove(index));
                        } else { index += 1; }
                    }
                }
                if leader.background {
                    can_run_background = false;
                } else {
                    slots -= 1;
                    if leader.state == "waiting" {
                        runtime.last_sync = leader.rule.is_some();
                        running_sync |= runtime.last_sync;
                    }
                }
                for work in &mut group {
                    if work.state == "waiting" {
                        work.attempt += 1;
                        work.state = "running".into();
                        held.push(work.clone());
                    } else { work.state = "checking".into(); }
                    tx.execute("UPDATE items SET state=?4, attempt=?5, revision=revision+1 WHERE account=?1 AND job=?2 AND id=?3", params![account, work.job, work.id, work.state, work.attempt])?;
                }
                chosen.push(group);
            }
            Ok(chosen)
        })?;
        for group in work {
            let progress = Arc::new(Progress::default());
            for work in &group {
                runtime.active.insert(work.id.clone(), progress.clone());
            }
            let queue = self.clone();
            let account = account.to_owned();
            let cloud = cloud.clone();
            let jobs = if group[0].background {
                &mut runtime.background
            } else {
                &mut runtime.jobs
            };
            jobs.spawn(async move {
                if group.len() == 1 {
                    execute::run(&queue, &account, cloud, &group[0], progress).await;
                } else {
                    batch::run_trash_group(&queue, &account, cloud, &group).await;
                }
                if let Ok(mut runtime) = queue.runtime.lock() {
                    for work in &group {
                        runtime.active.remove(&work.id);
                    }
                }
            });
        }
        Ok(())
    }
}

pub(super) fn works(conn: &rusqlite::Connection, account: &str) -> Result<Vec<Work>> {
    let mut query = conn.prepare("
        SELECT i.job,i.id,j.rule,i.step,CASE WHEN i.state='recheck' AND i.retry_at>?2 THEN 'checking' ELSE i.state END,i.attempt,j.background
        FROM items i JOIN jobs j ON j.account=i.account AND j.id=i.job
        WHERE i.account=?1 AND i.state IN ('running','unknown','checking','recheck','waiting') AND (
            i.state IN ('running','unknown','checking','recheck')
            OR (i.state='waiting' AND i.control='run' AND j.control='run'
                AND (i.parent IS NULL OR EXISTS (
                    SELECT 1 FROM items p WHERE p.account=i.account AND p.job=i.job AND p.id=i.parent AND p.state='done'))))
        ORDER BY i.state!='recheck',j.priority,i.priority")?;
    let mut rows = query.query(params![account, now()])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        result.push(Work {
            background: row.get(6)?,
            job: row.get(0)?,
            id: row.get(1)?,
            rule: row.get(2)?,
            step: serde_json::from_str(&row.get::<_, String>(3)?)?,
            state: row.get(4)?,
            attempt: row.get(5)?,
        });
    }
    Ok(result)
}

fn foreign_local_holds(conn: &rusqlite::Connection, account: &str) -> Result<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT json_extract(step,'$.target') FROM items
        WHERE account<>?1 AND state IN ('unknown','running','checking','recheck')
          AND json_extract(step,'$.op')='Download'",
    )?;
    Ok(statement
        .query_map([account], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

fn local_overlap(left: &str, right: &str) -> bool {
    let left = plan::local_key(&left.replace('\\', "/"));
    let right = plan::local_key(&right.replace('\\', "/"));
    left == right
        || left
            .strip_prefix(&right)
            .is_some_and(|rest| rest.starts_with('/'))
        || right
            .strip_prefix(&left)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn conflict(a: &Work, b: &Work) -> bool {
    if a.id == b.id {
        return false;
    }
    let keys = |work: &Work| {
        let mut keys = Vec::new();
        let step = &work.step;
        if !step.target.is_empty() {
            let local = matches!(step.op, Operation::Download);
            keys.push((local, step.target.replace('\\', "/").to_lowercase()));
        }
        if matches!(
            step.op,
            Operation::Move | Operation::Remove | Operation::Rename
        ) {
            keys.push((false, step.source.path.to_lowercase()));
        }
        if matches!(step.op, Operation::Restore | Operation::Purge) {
            keys.push((false, format!("trash:{}", step.source.id)));
        }
        keys
    };
    let a = keys(a);
    let b = keys(b);
    a.iter().any(|(local, a)| {
        b.iter().any(|(other, b)| {
            local == other
                && (a == b
                    || a.strip_prefix(b)
                        .is_some_and(|suffix| suffix.starts_with('/'))
                    || b.strip_prefix(a)
                        .is_some_and(|suffix| suffix.starts_with('/')))
        })
    })
}

pub(super) fn sweep(tx: &Transaction<'_>, account: &str) -> Result<()> {
    // 可重试的父项失败后保留依赖。只有父项真正完成才恢复其子项。
    tx.execute(
        "
        UPDATE items SET state=CASE WHEN control='pause' THEN 'paused' ELSE 'waiting' END,
            detail=NULL,revision=revision+1
        WHERE account=?1 AND state='blocked' AND EXISTS(
            SELECT 1 FROM items p WHERE p.account=items.account AND p.job=items.job
                AND p.id=items.parent AND p.state='done')",
        [account],
    )?;
    while tx.execute("
        UPDATE items SET state=CASE
            WHEN EXISTS(SELECT 1 FROM items p WHERE p.account=items.account AND p.job=items.job
                AND p.id=items.parent AND p.state IN ('skipped','cancelled')) THEN 'skipped'
            ELSE 'blocked' END,
            detail='父目录未完成',revision=revision+1
        WHERE account=?1 AND state IN ('waiting','blocked') AND (
            state='waiting' AND EXISTS(SELECT 1 FROM items p WHERE p.account=items.account AND p.job=items.job
                AND p.id=items.parent AND p.state IN ('failed','blocked','skipped','cancelled'))
            OR state='blocked' AND EXISTS(SELECT 1 FROM items p WHERE p.account=items.account AND p.job=items.job
                AND p.id=items.parent AND p.state IN ('skipped','cancelled'))
        )", [account])? != 0 {}
    tx.execute("UPDATE jobs SET finished=?2 WHERE account=?1 AND finished IS NULL AND NOT EXISTS(SELECT 1 FROM items i WHERE i.account=jobs.account AND i.job=jobs.id AND i.state IN ('waiting','running','checking','unknown','recheck','paused'))", params![account, now()])?;
    // 只自动收起成功记录，失败和未确认记录保留到用户处理。
    tx.execute(
        "UPDATE jobs SET background=2 WHERE account=?1 AND background=1 AND finished<=?2
        AND NOT EXISTS(SELECT 1 FROM items i WHERE i.account=jobs.account AND i.job=jobs.id
        AND i.state NOT IN ('done','skipped'))",
        params![account, now() - 30],
    )?;
    tx.execute(
        "DELETE FROM jobs WHERE account=?1 AND background!=1 AND finished < ?2
        AND NOT EXISTS(SELECT 1 FROM rules r WHERE r.account=jobs.account AND r.active_job=jobs.id)
        AND NOT EXISTS(SELECT 1 FROM items i WHERE i.account=jobs.account AND i.job=jobs.id
            AND i.state IN ('waiting','running','checking','unknown','recheck','paused'))",
        params![account, now() - 30 * 24 * 60 * 60],
    )?;
    Ok(())
}
