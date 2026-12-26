use super::{Queue, Step, request::revision_of};
use crate::protocol::{
    Evidence, Filter, Operation, PurgeProgress, State, Status, TASK_PAGE, Task, TaskQuery, Totals,
};
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use std::sync::atomic::Ordering;

impl Queue {
    pub(crate) fn purge_progress(&self, account: &str, job: &str) -> Result<PurgeProgress> {
        self.store.read(|conn| {
            let mut progress = conn.query_row(
                "SELECT count(*), count(*) FILTER (WHERE state='done'),
                        count(*) FILTER (WHERE state IN ('waiting','running','checking','recheck')),
                        count(*) FILTER (WHERE state IN ('checking','recheck')),
                        coalesce((SELECT trash FROM changes WHERE account=?1),0),
                        count(*) FILTER (WHERE state='unknown')
                 FROM items WHERE account=?1 AND job=?2",
                params![account, job],
                |row| {
                    Ok(PurgeProgress {
                        total: row.get(0)?,
                        done: row.get(1)?,
                        pending: row.get(2)?,
                        checking: row.get(3)?,
                        trash_changed: row.get(4)?,
                        unknown: row.get(5)?,
                        remaining_purges: 0,
                        issues: Vec::new(),
                    })
                },
            )?;
            anyhow::ensure!(progress.total > 0, "未找到永久删除批次");
            if progress.pending == 0 {
                // 完成回执可能先于下一帧快照到达。立即退出时只提示其他仍在进行的删除。
                progress.remaining_purges = conn.query_row(
                    "SELECT count(*) FROM items WHERE account=?1 AND tracking=1
                     AND state IN ('waiting','running','checking','recheck') AND json_extract(step,'$.op')='Purge'",
                    [account], |row| row.get(0))?;
            }
            if progress.pending == 0 && progress.done < progress.total {
                let mut query = conn.prepare(
                    "SELECT ordinal, json_extract(step,'$.source.name'), state, detail
                     FROM items WHERE account=?1 AND job=?2 AND state!='done' ORDER BY ordinal",
                )?;
                progress.issues = query
                    .query_map(params![account, job], |row| {
                        let index = row.get::<_, usize>(0)? + 1;
                        let name: String = row.get(1)?;
                        let status = match row.get::<_, String>(2)?.as_str() {
                            "failed" => "删除失败",
                            "cancelled" | "skipped" | "paused" => "未删除",
                            _ => "结果未确认",
                        };
                        let detail = row.get::<_, Option<String>>(3)?.unwrap_or_default();
                        Ok(format!("{index}. {name} · {status}  {detail}"))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
            }
            Ok(progress)
        })
    }

    // 进度变化不写数据库。只读取少量在途计数，无变化时不查询或编码快照。
    pub(crate) fn stamp(&self) -> Result<(u64, Vec<(String, u64)>)> {
        let runtime = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("任务队列不可用"))?;
        Ok((
            self.store.generation(),
            runtime
                .active
                .iter()
                .map(|(id, p)| (id.clone(), p.0.load(Ordering::Relaxed)))
                .collect(),
        ))
    }

    #[cfg(test)]
    pub(crate) fn state_for_test(&self, account: &str) -> Result<State> {
        self.page(account, &TaskQuery::default())
    }

    pub(crate) fn page(&self, account: &str, view: &TaskQuery) -> Result<State> {
        let active = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("任务队列不可用"))?
            .active
            .clone();
        self.store
            .read(|conn| snapshot(conn, account, view, &active))
    }
}

fn snapshot(
    conn: &rusqlite::Connection,
    account: &str,
    view: &TaskQuery,
    active: &std::collections::HashMap<String, std::sync::Arc<super::Progress>>,
) -> Result<State> {
    let mut totals = Totals {
        query: Some(view.clone()),
        page: view.page,
        ..Default::default()
    };
    let mut counts = conn.prepare("SELECT CASE WHEN json_extract(step,'$.op')='Purge' THEN 'purging' ELSE state END,count(*) FROM items WHERE account=?1 AND tracking=1 AND state IN ('waiting','running','paused','checking','recheck') GROUP BY 1")?;
    for row in counts.query_map([account], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, usize>(1)?))
    })? {
        let (state, n) = row?;
        match state.as_str() {
            "purging" => totals.purging = n,
            "waiting" => totals.waiting = n,
            "paused" => totals.paused = n,
            _ => totals.running += n,
        }
    }
    totals.has_done = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM items WHERE account=?1 AND tracking=1 AND state='done' AND json_extract(step,'$.op')!='Purge')",
        [account],
        |r| r.get(0),
    )?;
    (totals.files_changed, totals.trash_changed) = conn
        .query_row(
            "SELECT files,trash FROM changes WHERE account=?1",
            [account],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or_default();
    let filter = match view.filter {
        Filter::All => "1",
        Filter::Upload => "j.rule IS NULL AND json_extract(i.step,'$.op')='Upload'",
        Filter::Download => "j.rule IS NULL AND json_extract(i.step,'$.op')='Download'",
        Filter::Sync => "j.rule IS NOT NULL",
        Filter::Done => "i.state='done'",
        Filter::Unknown => {
            "(i.state='unknown' OR (i.state='skipped' AND j.rule IS NOT NULL AND (i.detail LIKE '目标已存在%' OR i.detail LIKE '目标端已变化%')))"
        }
        Filter::Hidden => "i.state='unknown'",
    };
    // 活动项保留优先级，历史从新到旧走部分索引。先限定行号，再读取步骤和回执。
    let scope = format!(
        "WHERE i.account=?1 AND i.tracking=?2 AND (?3 IS NULL OR j.id=?3) AND (?4 IS NULL OR j.rule=?4) AND json_extract(i.step,'$.op')!='Purge' AND {filter}"
    );
    let sql = format!("WITH page AS MATERIALIZED (
        SELECT * FROM (SELECT i.rowid AS n FROM items i INDEXED BY items_active
            JOIN jobs j ON j.account=i.account AND j.id=i.job {scope} AND i.state NOT IN ('done','cancelled')
            ORDER BY j.priority,i.priority,i.rowid)
        UNION ALL
        SELECT * FROM (SELECT i.rowid AS n FROM items i INDEXED BY items_recent
            JOIN jobs j ON j.account=i.account AND j.id=i.job {scope} AND i.state IN ('done','cancelled')
            ORDER BY i.rowid DESC)
        LIMIT ?5 OFFSET ?6)
        SELECT i.id,i.job,j.rule,i.step,i.state,i.detail,i.actual,i.revision,
            j.created,i.attempt,(SELECT count(*) FROM effects e WHERE e.account=i.account AND e.job=i.job AND e.item=i.id AND e.attempt=i.attempt AND e.receipt IS NOT NULL),
            EXISTS(SELECT 1 FROM items peer WHERE peer.account=i.account AND peer.job=i.job
                AND peer.tracking=1 AND peer.id<>i.id)
        FROM page CROSS JOIN items i ON i.rowid=page.n CROSS JOIN jobs j ON j.account=i.account AND j.id=i.job");
    let mut query = conn.prepare(&sql)?;
    let mut rows = query.query(params![
        account,
        view.filter != Filter::Hidden,
        view.job,
        view.rule,
        TASK_PAGE + 1,
        i64::from(view.page) * TASK_PAGE as i64
    ])?;
    let mut tasks = Vec::new();
    while let Some(row) = rows.next()? {
        if tasks.len() == TASK_PAGE {
            totals.more = true;
            break;
        }
        let id: String = row.get(0)?;
        let step: Step = serde_json::from_str(&row.get::<_, String>(3)?)?;
        let status = status(&row.get::<_, String>(4)?);
        let bytes = active.get(&id).map_or_else(
            || {
                if status == Status::Done {
                    step.source.size.unwrap_or(0)
                } else {
                    0
                }
            },
            |progress| progress.0.load(Ordering::Relaxed),
        );
        let path = if matches!(status, Status::Unknown | Status::Running)
            && (matches!(step.op, Operation::Restore)
                || (step.decision == crate::protocol::Decision::KeepBoth
                    && matches!(
                        step.op,
                        Operation::Copy | Operation::Move | Operation::Rename | Operation::Upload
                    )))
        {
            String::new()
        } else if step.source.dir && matches!(step.op, Operation::Upload) {
            step.target.clone()
        } else {
            row.get::<_, Option<String>>(6)?
                .unwrap_or(step.target.clone())
        };
        tasks.push(Task {
            evidence: Evidence {
                created: row.get(8)?,
                modified: step.source.modified,
                attempt: row.get(9)?,
                hash: step.hash,
                existing_hash: step.existing_hash,
                receipts: row.get(10)?,
                hidden: view.filter == Filter::Hidden,
            },
            id,
            job: row.get(1)?,
            has_job_peers: row.get(11)?,
            rule: row.get(2)?,
            op: step.op.clone(),
            name: step.source.name,
            source: step.source.path,
            target: path,
            status,
            bytes,
            total: step.source.size,
            detail: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
            revision: row.get(7)?,
        });
    }
    Ok(State {
        totals,
        limit: conn.query_row(
            "SELECT parallelism FROM service_settings WHERE id=1",
            [],
            |row| row.get(0),
        )?,
        revision: revision_of(conn)?,
        tasks,
        rules: crate::sync::rules(conn, account)?,
    })
}

fn status(state: &str) -> Status {
    match state {
        "running" | "checking" | "recheck" => Status::Running,
        "paused" => Status::Paused,
        "failed" => Status::Failed,
        "unknown" => Status::Unknown,
        "done" => Status::Done,
        "cancelled" => Status::Cancelled,
        "skipped" | "blocked" => Status::Skipped,
        _ => Status::Waiting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{plan, tests::fixture};

    #[test]
    fn job_peers_include_filtered_tasks_but_exclude_removed_records() -> Result<()> {
        let (_temp, queue) = fixture();
        let step = plan::basic(
            Operation::Download,
            Default::default(),
            "/tmp/example".into(),
            None,
        );
        queue.store.write(|tx| {
            super::super::insert_job(tx, "a", None, &[step.clone(), step])?;
            tx.execute("UPDATE items SET state='done' WHERE ordinal=0", [])?;
            Ok(())
        })?;
        let done = queue.page(
            "a",
            &TaskQuery {
                filter: Filter::Done,
                ..Default::default()
            },
        )?;
        assert_eq!(done.tasks.len(), 1);
        assert!(done.tasks[0].has_job_peers);
        queue.store.write(|tx| {
            tx.execute("UPDATE items SET tracking=0 WHERE state='done'", [])?;
            Ok(())
        })?;
        let remaining = queue.state_for_test("a")?;
        assert_eq!(remaining.tasks.len(), 1);
        assert!(!remaining.tasks[0].has_job_peers);
        Ok(())
    }

    #[test]
    fn large_history_keeps_active_and_filtered_pages_bounded() -> Result<()> {
        let (_temp, queue) = fixture();
        let initial = queue.stamp()?;
        let step = plan::basic(
            Operation::Download,
            Default::default(),
            "/tmp/example".into(),
            None,
        );
        let raw = serde_json::to_string(&step)?;
        queue.store.write(|tx| {
            tx.execute(
                "INSERT INTO jobs(account,id,priority,created) VALUES('a','job',1,1)",
                [],
            )?;
            tx.execute(
                "WITH RECURSIVE seq(k) AS (SELECT 1 UNION ALL SELECT k+1 FROM seq WHERE k<110000)
                INSERT INTO items(account,job,id,ordinal,priority,step,state)
                SELECT 'a','job',printf('%036d',k),k,k,?1,'done' FROM seq",
                [raw],
            )?;
            super::super::insert_job(tx, "a", None, &[step])?;
            Ok(())
        })?;
        let stamp = queue.stamp()?;
        assert_ne!(stamp, initial);
        let start = std::time::Instant::now();
        let first = queue.state_for_test("a")?;
        let encoded = serde_json::to_vec(&first)?.len();
        eprintln!(
            "历史 110000 项，首屏 {encoded} 字节，查询耗时 {:?}",
            start.elapsed()
        );
        assert!(encoded < 1024 * 1024);
        assert_eq!(first.tasks.len(), TASK_PAGE);
        assert_eq!(first.tasks[0].status, Status::Waiting);
        assert!(!first.tasks[0].has_job_peers);
        assert!(first.tasks[1].has_job_peers);
        assert!(first.totals.more);
        let next = queue.page(
            "a",
            &TaskQuery {
                filter: Filter::Done,
                page: 1,
                ..Default::default()
            },
        )?;
        assert_eq!(next.totals.waiting, 1);
        assert!(next.tasks.iter().all(|t| t.status == Status::Done));
        assert!(
            !next
                .tasks
                .iter()
                .any(|t| first.tasks.iter().any(|old| old.id == t.id))
        );
        queue.store.write(|tx| {
            tx.execute("UPDATE jobs SET finished=1 WHERE account='missing'", [])?;
            Ok(())
        })?;
        assert_eq!(queue.stamp()?, stamp);
        queue.store.write(|tx| {
            super::super::scheduler::sweep(tx, "a")?;
            let work = super::super::scheduler::works(tx, "a")?;
            assert_eq!(work.len(), 1);
            assert_eq!(work[0].id, first.tasks[0].id);
            Ok(())
        })?;
        Ok(())
    }
}
