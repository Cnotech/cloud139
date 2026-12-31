use super::{Queue, Step, request::revision_of};
use crate::protocol::{
    Background, Evidence, Filter, Operation, State, Status, TASK_PAGE, Task, TaskQuery, Totals,
};
use crate::store::InvalidRecord;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use std::sync::atomic::Ordering;

impl Queue {
    pub(crate) fn background(&self, account: &str, job: &str) -> Result<Background> {
        self.store.read(|conn| {
            super::background::records(conn, account, Some(job), None)?
                .pop()
                .ok_or_else(|| anyhow::anyhow!("后台操作记录已移除"))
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
        self.page_for_test(account, &TaskQuery::default())
    }

    #[cfg(test)]
    pub(crate) fn page_for_test(&self, account: &str, view: &TaskQuery) -> Result<State> {
        self.page(account, view, None)
    }

    pub(crate) fn page(
        &self,
        account: &str,
        view: &TaskQuery,
        detail: Option<&(String, usize)>,
    ) -> Result<State> {
        let active = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("任务队列不可用"))?
            .active
            .clone();
        self.store.read(|conn| {
            let result = snapshot(conn, account, view, &active, detail);
            // 上传和下载筛选先由 SQLite 解析步骤，失败时单独核实坏记录，不扩大批量操作范围。
            if let Err(error) = &result
                && matches!(view.filter, Filter::Upload | Filter::Download)
                && error.downcast_ref::<rusqlite::Error>().and_then(rusqlite::Error::sqlite_error_code)
                    == Some(rusqlite::ErrorCode::Unknown)
                && conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM items WHERE account=?1 AND NOT json_valid(step))",
                    [account], |row| row.get::<_, bool>(0),
                ).unwrap_or(false)
            {
                return result.map_err(|err| err.context(InvalidRecord::TASK));
            }
            result
        })
    }
}

// 列表、跨页统计和写入使用同一条件，i 为传输项，j 为所属任务批次。
pub(super) fn transfer_filter(filter: Filter) -> &'static str {
    match filter {
        Filter::All => "1",
        Filter::Manual => "j.rule IS NULL",
        Filter::Upload => "j.rule IS NULL AND json_extract(i.step,'$.op')='Upload'",
        Filter::Download => "j.rule IS NULL AND json_extract(i.step,'$.op')='Download'",
        Filter::Sync => "j.rule IS NOT NULL",
        Filter::Done => "i.state='done'",
        Filter::Unknown => {
            "(i.state='unknown' OR (i.state='skipped' AND j.rule IS NOT NULL AND (i.detail LIKE '目标已存在%' OR i.detail LIKE '目标端已变化%')))"
        }
        Filter::Hidden => "i.state='unknown'",
    }
}

fn snapshot(
    conn: &rusqlite::Connection,
    account: &str,
    view: &TaskQuery,
    active: &std::collections::HashMap<String, std::sync::Arc<super::Progress>>,
    detail: Option<&(String, usize)>,
) -> Result<State> {
    let mut totals = Totals {
        query: view.clone(),
        ..Default::default()
    };
    totals.background = super::background::records(conn, account, None, detail)?;
    let filter = if view.rule.is_some() && view.filter == Filter::Unknown {
        crate::sync::ISSUE_SQL
    } else {
        transfer_filter(view.filter)
    };
    let mut counts = conn.prepare(&format!(
        "SELECT i.state,count(*),max(({filter}) AND (?2 IS NULL OR j.rule=?2))
        FROM items i JOIN jobs j ON j.account=i.account AND j.id=i.job
        WHERE i.account=?1 AND i.tracking=1 AND j.background=0
        AND i.state IN ('waiting','running','paused','checking','recheck') GROUP BY i.state"
    ))?;
    for row in counts.query_map(params![account, view.rule], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, usize>(1)?,
            r.get::<_, bool>(2)?,
        ))
    })? {
        let (state, n, matches) = row?;
        match state.as_str() {
            "waiting" => totals.waiting = n,
            "paused" => totals.paused = n,
            _ => totals.running += n,
        }
        if state == "paused" {
            totals.has_paused |= matches;
        } else {
            totals.has_active |= matches;
        }
    }
    totals.has_done = conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM items i JOIN jobs j ON j.account=i.account AND j.id=i.job
            WHERE i.account=?1 AND i.tracking=1 AND i.state='done' AND j.background=0
            AND (?2 IS NULL OR j.rule=?2) AND {filter})"
        ),
        params![account, view.rule],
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
    if totals.files_changed > 0 {
        totals.changed_paths = conn
            .query_row(
                "SELECT source,target FROM last_file_change WHERE account=?1",
                [account],
                |r| {
                    Ok([r.get::<_, Option<String>>(0)?, r.get(1)?]
                        .into_iter()
                        .flatten()
                        .collect())
                },
            )
            .optional()?
            .unwrap_or_default();
    }
    // 活动项保留优先级，历史从新到旧走部分索引。先限定行号，再读取步骤和回执。
    let tracking = if view.rule.is_some() && view.filter == Filter::Unknown {
        "?2=1"
    } else {
        "i.tracking=?2"
    };
    let scope = format!(
        "WHERE i.account=?1 AND {tracking} AND (?3 IS NULL OR j.rule=?3) AND j.background=0 AND {filter}"
    );
    let sql = format!("WITH page AS MATERIALIZED (
        SELECT * FROM (SELECT i.rowid AS n FROM items i INDEXED BY items_active
            JOIN jobs j ON j.account=i.account AND j.id=i.job {scope} AND i.state NOT IN ('done','cancelled')
            ORDER BY CASE i.state WHEN 'waiting' THEN 1 WHEN 'paused' THEN 2 WHEN 'unknown' THEN 3
                WHEN 'failed' THEN 4 WHEN 'skipped' THEN 5 WHEN 'blocked' THEN 6 WHEN 'deferred' THEN 7 ELSE 0 END,
                j.priority,i.priority,i.rowid)
        UNION ALL
        SELECT * FROM (SELECT i.rowid AS n FROM items i INDEXED BY items_recent
            JOIN jobs j ON j.account=i.account AND j.id=i.job {scope}
            AND i.state IN ('done','cancelled') AND i.state='done' ORDER BY i.rowid DESC)
        UNION ALL
        SELECT * FROM (SELECT i.rowid AS n FROM items i INDEXED BY items_recent
            JOIN jobs j ON j.account=i.account AND j.id=i.job {scope}
            AND i.state IN ('done','cancelled') AND i.state='cancelled' ORDER BY i.rowid DESC)
        LIMIT ?4 OFFSET ?5)
        SELECT i.id,i.job,j.rule,i.step,i.state,i.detail,i.actual,i.revision,
            j.created,i.attempt,(SELECT count(*) FROM effects e WHERE e.account=i.account AND e.job=i.job AND e.item=i.id AND e.attempt=i.attempt AND e.receipt IS NOT NULL),
            i.tracking,i.parent
        FROM page CROSS JOIN items i ON i.rowid=page.n CROSS JOIN jobs j ON j.account=i.account AND j.id=i.job");
    let mut query = conn.prepare(&sql)?;
    let mut rows = query.query(params![
        account,
        view.filter != Filter::Hidden,
        view.rule,
        TASK_PAGE + 1,
        // 相邻窗口重叠一半，滚动加载时保留光标附近的任务。
        i64::from(view.page) * (TASK_PAGE / 2) as i64
    ])?;
    let mut tasks = Vec::new();
    while let Some(row) = rows.next()? {
        if tasks.len() == TASK_PAGE {
            totals.more = true;
            break;
        }
        let id: String = row.get(0)?;
        let step: Step = InvalidRecord::TASK.read(row, 3)?;
        let state = row.get::<_, String>(4)?;
        let status = status(&state);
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
        let path = if step.op == Operation::Restore {
            row.get::<_, Option<String>>(6)?.unwrap_or_default()
        } else if matches!(status, Status::Unknown | Status::Running)
            && (step.decision == crate::protocol::Decision::KeepBoth
                && matches!(
                    step.op,
                    Operation::SaveShare
                        | Operation::Copy
                        | Operation::Move
                        | Operation::Rename
                        | Operation::Upload
                ))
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
                hidden: !row.get::<_, bool>(11)?,
                blocked: state == "blocked",
                failed_parent: if state == "blocked" {
                    failed_parent(conn, account, row.get(1)?, row.get(12)?, row.get(2)?)?
                } else {
                    None
                },
            },
            id,
            job: row.get(1)?,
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

// 逐级定位真正失败的目录，避免让用户重试尚未执行的子项。
fn failed_parent(
    conn: &rusqlite::Connection,
    account: &str,
    job: String,
    parent: String,
    rule: Option<String>,
) -> Result<Option<Box<Task>>> {
    let failed=conn.query_row("WITH RECURSIVE parents(id,parent,state) AS (
        SELECT id,parent,state FROM items WHERE account=?1 AND job=?2 AND id=?3
        UNION SELECT i.id,i.parent,i.state FROM items i JOIN parents p ON i.id=p.parent WHERE i.account=?1 AND i.job=?2)
        SELECT i.id,i.step,i.detail,i.revision FROM items i JOIN parents p ON i.id=p.id WHERE i.account=?1 AND i.job=?2 AND p.state='failed' LIMIT 1",
        params![account,job,parent], |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?,r.get(3)?))).optional()?;
    let Some((id, raw, detail, revision)) = failed else {
        return Ok(None);
    };
    let step: Step = InvalidRecord::TASK.decode(&raw)?;
    Ok(Some(Box::new(Task {
        evidence: Evidence::default(),
        id,
        job,
        rule,
        op: step.op,
        name: step.source.name,
        source: step.source.path,
        target: step.target,
        status: Status::Failed,
        bytes: 0,
        total: None,
        detail: detail.unwrap_or_default(),
        revision,
    })))
}

fn status(state: &str) -> Status {
    match state {
        "running" | "checking" | "recheck" => Status::Running,
        "paused" => Status::Paused,
        "failed" => Status::Failed,
        "unknown" => Status::Unknown,
        "done" => Status::Done,
        "cancelled" => Status::Cancelled,
        "deferred" => Status::Deferred,
        "skipped" | "blocked" => Status::Skipped,
        _ => Status::Waiting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{plan, tests::fixture};

    #[test]
    fn damaged_steps_are_reported_even_when_sqlite_filters_first() -> Result<()> {
        let (_temp, queue) = fixture();
        queue.store.write(|tx| {
            tx.execute_batch(
                "INSERT INTO jobs(account,id,priority,created) VALUES('a','j',0,0);
                INSERT INTO items(account,job,id,ordinal,priority,step,state)
                VALUES('a','j','i',0,0,'{','unknown')",
            )?;
            Ok(())
        })?;
        for filter in [Filter::All, Filter::Upload, Filter::Download] {
            let error = queue
                .page_for_test(
                    "a",
                    &TaskQuery {
                        filter,
                        ..Default::default()
                    },
                )
                .unwrap_err();
            assert_eq!(
                error.downcast_ref::<InvalidRecord>(),
                Some(&InvalidRecord::TASK),
                "{error:#}"
            );
        }
        Ok(())
    }

    #[test]
    fn removed_records_are_excluded_from_transfers() -> Result<()> {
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
        let done = queue.page_for_test(
            "a",
            &TaskQuery {
                filter: Filter::Done,
                ..Default::default()
            },
        )?;
        assert_eq!(done.tasks.len(), 1);
        assert_eq!(done.tasks[0].status, Status::Done);
        queue.store.write(|tx| {
            tx.execute("UPDATE items SET tracking=0 WHERE state='done'", [])?;
            Ok(())
        })?;
        let remaining = queue.state_for_test("a")?;
        assert_eq!(remaining.tasks.len(), 1);
        assert_eq!(remaining.tasks[0].status, Status::Waiting);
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
        assert!(first.totals.more);
        let next = queue.page_for_test(
            "a",
            &TaskQuery {
                filter: Filter::Done,
                page: 2,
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
            let work = super::super::scheduler::works_for_test(tx, "a")?;
            assert_eq!(work.len(), 1);
            assert_eq!(work[0].id, first.tasks[0].id);
            Ok(())
        })?;
        Ok(())
    }
}
