use crate::store::InvalidRecord;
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
        if runtime
            .active_account
            .as_deref()
            .is_some_and(|old| old != account)
        {
            runtime.shares.clear();
        }
        runtime.active_account = Some(account.into());
        let limit = usize::from(self.store.parallelism()?);
        let work = self.store.write(|tx| {
            sweep(tx, account)?;
            if !runtime.shares.is_empty(){
                let mut query=tx.prepare("SELECT EXISTS(SELECT 1 FROM items WHERE account=?1 AND job=?2 AND state IN ('waiting','running','paused'))")?;
                runtime.shares.retain(|job,_|query.query_row(params![account,job],|row|row.get::<_,bool>(0)).unwrap_or(true));
            }
            // 独立派发一组文件管理操作，传输名额占满时也能执行。
            let slots = limit.saturating_sub(runtime.jobs.len());
            let background = runtime.background.is_empty();
            if slots == 0 && !background { return Ok(Vec::new()); }
            let mut chosen = select_work(tx, account, slots, background, limit, &mut runtime.last_sync)?;
            for group in &mut chosen {
                for work in group {
                    if work.state == "waiting" {
                        work.attempt += 1;
                        work.state = "running".into();
                    } else { work.state = "checking".into(); }
                    tx.execute("UPDATE items SET state=?4, attempt=?5, revision=revision+1 WHERE account=?1 AND job=?2 AND id=?3", params![account, work.job, work.id, work.state, work.attempt])?;
                }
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
                queue.wake.notify_one();
            });
        }
        Ok(())
    }
}

fn work(row: &rusqlite::Row<'_>) -> Result<Work> {
    Ok(Work {
        background: row.get(6)?,
        job: row.get(0)?,
        id: row.get(1)?,
        rule: row.get(2)?,
        step: InvalidRecord::TASK.read(row, 3)?,
        state: row.get(4)?,
        attempt: row.get(5)?,
    })
}

// 未确认项仍占用路径。等候中的任务通过独立游标按需读取，不设可能截断可运行项的上限。
fn holds(conn: &rusqlite::Connection, account: &str) -> Result<Vec<Work>> {
    let mut query = conn.prepare("
        SELECT i.job,i.id,j.rule,i.step,CASE WHEN i.state='recheck' AND i.retry_at>?2 THEN 'checking' ELSE i.state END,i.attempt,j.background
        FROM items i JOIN jobs j ON j.account=i.account AND j.id=i.job
        WHERE i.account=?1 AND i.state IN ('running','unknown','checking','recheck')
        ORDER BY j.priority,i.priority")?;
    let mut rows = query.query(params![account, now()])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        result.push(work(row)?);
    }
    Ok(result)
}

const WAITING: &str = "
    SELECT i.job,i.id,j.rule,i.step,i.state,i.attempt,j.background
    FROM jobs j INDEXED BY jobs_priority CROSS JOIN items i INDEXED BY items_waiting
    WHERE j.account=?1 AND j.control='run' AND j.background=?2 AND (j.rule IS NOT NULL)=?3
      AND i.account=j.account AND i.job=j.id AND i.state='waiting' AND i.control='run'
      AND (i.parent IS NULL OR EXISTS (SELECT 1 FROM items p WHERE p.account=i.account
           AND p.job=i.job AND p.id=i.parent AND p.state='done'))
    ORDER BY j.priority,j.rowid,i.priority,i.rowid";

fn next_ready(
    rows: &mut rusqlite::Rows<'_>,
    held: &[Work],
    local_holds: &[String],
    job: Option<&str>,
) -> Result<Option<Work>> {
    while let Some(row) = rows.next()? {
        if let Some(job) = job
            && row.get_ref(0)?.as_str()? != job
        {
            break;
        }
        let candidate = work(row)?;
        if matches!(candidate.step.op, Operation::Download)
            && local_holds
                .iter()
                .any(|target| local_overlap(target, &candidate.step.target))
        {
            continue;
        }
        if !held.iter().any(|other| conflict(&candidate, other)) {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

fn select_work(
    conn: &rusqlite::Connection,
    account: &str,
    mut slots: usize,
    mut background: bool,
    limit: usize,
    last_sync: &mut bool,
) -> Result<Vec<Vec<Work>>> {
    let mut held = holds(conn, account)?;
    let mut chosen = Vec::new();
    for item in held.iter().filter(|w| w.state == "recheck") {
        if item.background && background {
            background = false;
        } else if !item.background && slots > 0 {
            slots -= 1;
        } else {
            continue;
        }
        chosen.push(vec![item.clone()]);
    }
    if !background && slots == 0 {
        return Ok(chosen);
    }
    let local_holds = foreign_local_holds(conn, account)?;
    if background {
        let mut stmt = conn.prepare(WAITING)?;
        let mut rows = stmt.query(params![account, true, false])?;
        if let Some(first) = next_ready(&mut rows, &held, &local_holds, None)? {
            let mut group = vec![first];
            if matches!(group[0].step.op, Operation::Restore | Operation::Purge) {
                while group.len() < 100 {
                    let Some(next) =
                        next_ready(&mut rows, &held, &local_holds, Some(&group[0].job))?
                    else {
                        break;
                    };
                    if next.step.op != group[0].step.op {
                        break;
                    }
                    group.push(next);
                }
            }
            held.extend(group.iter().cloned());
            chosen.push(group);
        }
    }
    let mut running_sync = held
        .iter()
        .any(|w| w.state == "running" && w.rule.is_some());
    let mut manual = conn.prepare(WAITING)?;
    let mut sync = conn.prepare(WAITING)?;
    let mut queues = [
        manual.query(params![account, false, false])?,
        sync.query(params![account, false, true])?,
    ];
    for _ in 0..slots {
        let preferred = usize::from(if limit == 1 {
            !*last_sync
        } else {
            !running_sync
        });
        let next = match next_ready(&mut queues[preferred], &held, &local_holds, None)? {
            Some(item) => item,
            None => {
                let Some(item) = next_ready(&mut queues[1 - preferred], &held, &local_holds, None)?
                else {
                    break;
                };
                item
            }
        };
        *last_sync = next.rule.is_some();
        running_sync |= *last_sync;
        held.push(next.clone());
        chosen.push(vec![next]);
    }
    Ok(chosen)
}

#[cfg(test)]
pub(super) fn works_for_test(conn: &rusqlite::Connection, account: &str) -> Result<Vec<Work>> {
    let mut items = holds(conn, account)?;
    let mut stmt = conn.prepare(WAITING)?;
    for (bg, sync) in [(false, false), (false, true), (true, false)] {
        let mut rows = stmt.query(params![account, bg, sync])?;
        while let Some(row) = rows.next()? {
            items.push(work(row)?);
        }
    }
    Ok(items)
}

fn foreign_local_holds(conn: &rusqlite::Connection, account: &str) -> Result<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT step FROM items WHERE account<>?1 AND state IN ('unknown','running','checking','recheck')",
    )?;
    let mut rows = statement.query([account])?;
    let mut targets = Vec::new();
    while let Some(row) = rows.next()? {
        let step: super::Step = InvalidRecord::TASK.read(row, 0)?;
        if step.op == Operation::Download {
            targets.push(step.target);
        }
    }
    Ok(targets)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Item;

    #[test]
    fn unreadable_foreign_holds_block_dispatch_without_disabling_writes() -> Result<()> {
        let (_dir, queue) = crate::queue::tests::fixture();
        queue.store.write(|tx| {
            tx.execute_batch(
                "INSERT INTO jobs(account,id,priority,created) VALUES('a','j',0,0);
                INSERT INTO items(account,job,id,ordinal,priority,step,state)
                VALUES('a','j','i',0,0,'{','unknown')",
            )?;
            Ok(())
        })?;
        let error = queue
            .store
            .write(|tx| foreign_local_holds(tx, "b"))
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<InvalidRecord>(),
            Some(&InvalidRecord::TASK)
        );
        queue.store.write(|_| Ok(()))
    }

    #[test]
    fn cursor_skips_conflicts_and_stops_decoding_when_full() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let queue = Queue::open(&dir.path().join("db"), crate::paths::Guard::new(vec![])?)?;
        let mut steps = Vec::new();
        for i in 0..104 {
            let path = if i == 102 { "/free" } else { "/held" };
            steps.push(plan::basic(
                Operation::Upload,
                Item::default(),
                path.into(),
                None,
            ));
        }
        queue.store.write(|tx| {
            super::super::insert_job(tx, "a", None, &steps)?;
            tx.execute("UPDATE items SET state='unknown' WHERE ordinal=0", [])?;
            // 末行不是可解析的步骤，名额用完后不应再读取。
            tx.execute("UPDATE items SET step='{}' WHERE ordinal=103", [])?;
            let groups = select_work(tx, "a", 1, true, 1, &mut false)?;
            assert_eq!(groups.len(), 1);
            assert_eq!(groups[0][0].step.target, "/free");
            Ok(())
        })
    }
}
