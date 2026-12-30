use super::Step;
use crate::protocol::{Background, Operation};
use crate::store::InvalidRecord;
use anyhow::{Result, ensure};
use rusqlite::{Connection, Transaction, params};

// 常规快照只传批次摘要，详细条目只读当前弹窗的这一页。
pub(super) fn records(
    conn: &Connection,
    account: &str,
    job: Option<&str>,
    detail: Option<&(String, usize)>,
) -> Result<Vec<Background>> {
    let mut statement = conn.prepare(
        "SELECT j.id, head.step, count(*),
            count(*) FILTER (WHERE i.state='done'),
            count(*) FILTER (WHERE i.state IN ('waiting','running','recheck','checking')),
            count(*) FILTER (WHERE i.state='running'),
            count(*) FILTER (WHERE i.state IN ('recheck','checking')),
            count(*) FILTER (WHERE i.state='unknown'),
            count(*) FILTER (WHERE i.state='skipped')
         FROM jobs j JOIN items i ON i.account=j.account AND i.job=j.id
         JOIN items head ON head.account=j.account AND head.job=j.id AND head.ordinal=0
         WHERE j.account=?1 AND j.background=1 AND (?2 IS NULL OR j.id=?2)
         GROUP BY j.rowid ORDER BY j.created,j.rowid",
    )?;
    let mut rows = statement.query(params![account, job])?;
    let mut records = Vec::new();
    while let Some(row) = rows.next()? {
        let head: Step = InvalidRecord::TASK.read(row, 1)?;
        let mut entry = Background {
            job: row.get(0)?,
            op: head.op,
            label: head.source.name,
            total: row.get(2)?,
            done: row.get(3)?,
            pending: row.get(4)?,
            running: row.get(5)?,
            checking: row.get(6)?,
            unknown: row.get(7)?,
            skipped: row.get(8)?,
            offset: None,
            objects: vec![],
            issues: vec![],
        };
        if let Some((id, offset)) = detail
            && entry.job == *id
            && *offset < entry.total
        {
            fill_page(conn, account, &mut entry, *offset)?;
        }
        records.push(entry);
    }
    Ok(records)
}

fn fill_page(
    conn: &Connection,
    account: &str,
    entry: &mut Background,
    offset: usize,
) -> Result<()> {
    entry.offset = Some(offset);
    let mut query = conn.prepare(
        "SELECT ordinal,step,state,detail,actual FROM items WHERE account=?1 AND job=?2
         ORDER BY state NOT IN ('failed','unknown','cancelled','released'),ordinal LIMIT ?3",
    )?;
    let mut rows = query.query(params![
        account,
        entry.job,
        offset
            .saturating_add(crate::protocol::TASK_PAGE)
            .min(entry.total)
    ])?;
    while let Some(row) = rows.next()? {
        let step: Step = InvalidRecord::TASK.read(row, 1)?;
        let index = row.get::<_, usize>(0)? + 1;
        let source = if step.source.path.is_empty() {
            &step.source.name
        } else {
            &step.source.path
        };
        let actual: Option<String> = row.get(4)?;
        let target = actual
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&step.target);
        let object = match step.op {
            Operation::Mkdir => target.to_owned(),
            _ if target.is_empty() || source == target => source.clone(),
            _ => format!("{source} → {target}"),
        };
        let state: String = row.get(2)?;
        let label = match state.as_str() {
            "done" => "已完成",
            "skipped" => "已跳过",
            "waiting" => "等待中",
            "running" => "进行中",
            "checking" | "recheck" => "核查中",
            other => {
                let status = match other {
                    "unknown" => "结果未确认",
                    "failed" => "失败",
                    _ => "未执行",
                };
                let detail = row.get::<_, Option<String>>(3)?.unwrap_or_default();
                entry
                    .issues
                    .push(format!("{index}. {object} · {status}  {detail}"));
                continue;
            }
        };
        entry.objects.push(format!("{index}. {object} · {label}"));
    }
    Ok(())
}

pub(super) fn clear(tx: &Transaction<'_>, account: &str, jobs: &[String]) -> Result<()> {
    let mut clear = tx.prepare(
        "UPDATE jobs SET background=2 WHERE account=?1 AND id=?2 AND background=1
        AND NOT EXISTS(SELECT 1 FROM items WHERE account=?1 AND job=?2
        AND state NOT IN ('done','failed','skipped','cancelled','released'))",
    )?;
    let mut changed = 0;
    for job in jobs {
        changed += clear.execute(params![account, job])?;
    }
    ensure!(changed > 0, "没有可移除的已结束记录");
    Ok(())
}

pub(super) fn recheck(tx: &Transaction<'_>, account: &str, job: &str) -> Result<()> {
    let changed = tx.execute(
        "UPDATE items SET state='recheck',checks=0,retry_at=0,
        detail='正在只读核查',revision=revision+1 WHERE account=?1 AND job=?2 AND state='unknown'
        AND EXISTS(SELECT 1 FROM jobs WHERE account=?1 AND id=?2 AND background=1)",
        params![account, job],
    )?;
    ensure!(changed > 0, "没有待核查的条目");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{insert_job, plan, scheduler, tests::fixture};
    use crate::store::now;

    #[test]
    fn details_are_scoped_and_paged_with_problems_first() -> Result<()> {
        let (_temp, queue) = fixture();
        let steps: Vec<_> = (1..=129)
            .map(|i| {
                plan::basic(
                    Operation::Move,
                    crate::protocol::Item {
                        name: format!("文件{i}"),
                        ..Default::default()
                    },
                    format!("/目标/文件{i}"),
                    None,
                )
            })
            .collect();
        let job = queue.store.write(|tx| {
            let job = insert_job(tx, "甲", None, &steps)?;
            tx.execute("UPDATE items SET state='failed' WHERE ordinal=128", [])?;
            Ok(job)
        })?;
        let summary = queue.background("甲", &job)?;
        assert!(summary.objects.is_empty() && summary.issues.is_empty());
        assert_eq!(summary.total, 129);
        assert_eq!(summary.failed(), 1);
        let page = |account, offset| {
            queue.page(account, &Default::default(), Some(&(job.clone(), offset)))
        };
        let first = page("甲", 0)?.totals.background.remove(0);
        assert!(first.issues[0].contains("文件129"));
        assert_eq!(first.objects.len(), 127);
        let second = page("甲", 128)?.totals.background.remove(0);
        assert_eq!(second.objects.len(), 128);
        assert!(second.objects.last().unwrap().contains("文件128"));
        assert!(page("乙", 0)?.totals.background.is_empty());
        Ok(())
    }

    #[test]
    fn clean_only_finished_records_and_expire_only_successes() -> Result<()> {
        let (_temp, queue) = fixture();
        let jobs = queue.store.write(|tx| {
            let mut jobs = Vec::new();
            for (op, state) in [
                (Operation::Mkdir, "done"),
                (Operation::Rename, "failed"),
                (Operation::Copy, "unknown"),
                (Operation::Move, "waiting"),
                (Operation::Restore, "done"),
                (Operation::Remove, "running"),
                (Operation::Purge, "checking"),
                (Operation::Download, "done"),
            ] {
                let job = insert_job(
                    tx,
                    "甲",
                    None,
                    &[plan::basic(op, Default::default(), "/对象".into(), None)],
                )?;
                tx.execute(
                    "UPDATE items SET state=?1 WHERE job=?2",
                    params![state, job],
                )?;
                jobs.push(job);
            }
            scheduler::sweep(tx, "甲")?;
            Ok(jobs)
        })?;
        let state = queue.state_for_test("甲")?;
        assert_eq!(state.totals.background.len(), 7);
        assert_eq!(state.tasks.len(), 1);
        assert_eq!(state.tasks[0].op, Operation::Download);
        assert_eq!(state.totals.running + state.totals.waiting, 0);
        assert!(queue.store.write(|tx| clear(tx, "乙", &jobs)).is_err());
        assert!(queue.store.write(|tx| recheck(tx, "乙", &jobs[2])).is_err());
        queue.store.write(|tx| {
            tx.execute(
                "UPDATE jobs SET finished=?1 WHERE id=?2 OR id=?3",
                params![now() - 31, jobs[0], jobs[1]],
            )?;
            scheduler::sweep(tx, "甲")
        })?;
        assert!(queue.background("甲", &jobs[0]).is_err());
        assert_eq!(queue.background("甲", &jobs[1])?.failed(), 1);
        queue.store.write(|tx| clear(tx, "甲", &jobs))?;
        let state = queue.state_for_test("甲")?;
        assert_eq!(state.tasks.len(), 1);
        assert_eq!(state.totals.background.len(), 4);
        assert!(state.totals.background.iter().all(|r| !r.removable()));
        assert_eq!(queue.background("甲", &jobs[2])?.unknown, 1);
        Ok(())
    }
}
