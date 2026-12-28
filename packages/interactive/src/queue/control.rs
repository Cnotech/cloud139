use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, Transaction, params};

use super::request::revision_of;
use crate::protocol::{Action, Filter, Scope};

pub(super) fn control(
    tx: &Transaction<'_>,
    account: &str,
    scope: &Scope,
    action: Action,
    revision: u64,
) -> Result<()> {
    if let Scope::Rule(rule) = scope {
        return crate::sync::control(tx, account, rule, action, revision);
    }
    if let Scope::Task(id) = scope {
        let current: u64 = tx
            .query_row(
                "SELECT revision FROM items WHERE account=?1 AND id=?2 AND job IN (SELECT id FROM jobs WHERE account=?1 AND background=0)",
                params![account, id],
                |row| row.get(0),
            )
            .optional()?
            .context("任务不存在")?;
        ensure!(current == revision, "任务已变化，请刷新");
    } else {
        ensure!(revision_of(tx)? == revision, "队列已变化，请刷新");
    }
    let predicate = if let Scope::Filtered(filter) = scope {
        ensure!(
            match filter {
                Filter::Manual | Filter::Upload | Filter::Download | Filter::Sync => matches!(
                    action,
                    Action::Pause | Action::Resume | Action::Cancel | Action::Clear
                ),
                Filter::Done => action == Action::Clear,
                _ => false,
            },
            "此操作不适用于当前筛选"
        );
        super::snapshot::transfer_filter(*filter)
    } else {
        "1"
    };
    let (job, item) = match scope {
        Scope::Job(id) => (Some(id.as_str()), None),
        Scope::Task(id) => (None, Some(id.as_str())),
        Scope::All | Scope::Filtered(_) => (None, None),
        Scope::Rule(_) => unreachable!(),
    };
    if matches!(action, Action::Up | Action::Down) {
        if let Some(item) = item {
            let current: Option<(String, i64)> = tx
                .query_row(
                    "SELECT job,priority FROM items WHERE account=?1 AND id=?2 AND state='waiting'",
                    params![account, item],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let (job, position) = current.context("只可调整等待中的任务顺序")?;
            let sql = if action == Action::Up {
                "SELECT id,priority FROM items WHERE account=?1 AND job=?2 AND state='waiting' AND priority<?3 ORDER BY priority DESC LIMIT 1"
            } else {
                "SELECT id,priority FROM items WHERE account=?1 AND job=?2 AND state='waiting' AND priority>?3 ORDER BY priority LIMIT 1"
            };
            let other = tx
                .query_row(sql, params![account, job, position], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                })
                .optional()?;
            if let Some((other, priority)) = other {
                tx.execute("UPDATE items SET priority=CASE id WHEN ?3 THEN ?4 ELSE ?6 END,revision=revision+1 WHERE account=?1 AND job=?2 AND id IN (?3,?5)",
                    params![account,job,item,priority,other,position])?;
            }
            return Ok(());
        }
        let job = job.context("请先选择任务")?;
        let query = if action == Action::Up {
            "
            SELECT id,priority FROM jobs WHERE account=?1 AND background=0 AND priority<?3 AND EXISTS(SELECT 1 FROM items i WHERE i.account=jobs.account AND i.job=jobs.id AND i.state='waiting') ORDER BY priority DESC LIMIT 1"
        } else {
            "
            SELECT id,priority FROM jobs WHERE account=?1 AND background=0 AND priority>?3 AND EXISTS(SELECT 1 FROM items i WHERE i.account=jobs.account AND i.job=jobs.id AND i.state='waiting') ORDER BY priority LIMIT 1"
        };
        let priority: i64 = tx.query_row(
            "SELECT priority FROM jobs WHERE account=?1 AND background=0 AND id=?2
                AND EXISTS(SELECT 1 FROM items i WHERE i.account=jobs.account AND i.job=jobs.id AND i.state='waiting')",
            params![account, job],
            |row| row.get(0),
        ).optional()?.context("只可调整含等待任务的批次顺序")?;
        if let Some((other, order)) = tx
            .query_row(query, params![account, job, priority], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .optional()?
        {
            tx.execute("UPDATE jobs SET priority=CASE id WHEN ?2 THEN ?3 ELSE ?5 END WHERE account=?1 AND id IN (?2,?4)", params![account,job,order,other,priority])?;
        }
        return Ok(());
    }
    if item.is_none() {
        let job_update = match action {
            Action::Pause => Some(("pause", "run")),
            Action::Resume => Some(("run", "pause")),
            _ => None,
        };
        if let Some((next, current)) = job_update {
            tx.execute(
                &format!("UPDATE jobs AS j SET control=?3,revision=revision+1
                WHERE j.account=?1 AND (?2 IS NULL OR j.id=?2) AND j.control=?4 AND j.background=0
                    AND EXISTS(SELECT 1 FROM items i WHERE i.account=j.account AND i.job=j.id
                        AND i.state IN ('waiting','running','blocked','paused','failed') AND {predicate})"),
                params![account, job, next, current],
            )?;
        }
    }
    let filter = format!(" WHERE i.account=?1 AND (?2 IS NULL OR i.job=?2) AND (?3 IS NULL OR i.id=?3)
        AND EXISTS (SELECT 1 FROM jobs j WHERE j.account=i.account AND j.id=i.job AND j.background=0 AND {predicate})");
    let update = match action {
        Action::Pause => (
            "UPDATE items AS i SET control='pause',state=CASE WHEN state='waiting' THEN 'paused' ELSE state END,revision=revision+1",
            " AND state IN ('waiting','running','blocked') AND control!='cancel'",
        ),
        Action::Resume => (
            "UPDATE items AS i SET control='run',state=CASE WHEN state='paused' THEN 'waiting' ELSE state END,revision=revision+1",
            " AND state IN ('paused','running','blocked') AND control='pause'",
        ),
        Action::Cancel => (
            "UPDATE items AS i SET control='cancel',state=CASE WHEN state IN ('waiting','paused','blocked') THEN 'cancelled' ELSE state END,revision=revision+1",
            " AND state IN ('waiting','paused','running','blocked')",
        ),
        Action::Retry => (
            "UPDATE items AS i SET state='waiting',control='run',detail=NULL,checks=0,retry_at=0,revision=revision+1",
            " AND state='failed'",
        ),
        Action::Recheck => (
            "UPDATE items AS i SET state='recheck',tracking=1,checks=0,retry_at=0,detail='正在只读核查',revision=revision+1",
            " AND state='unknown'",
        ),
        Action::Release => {
            ensure!(item.is_some(), "请逐项核实目标");
            let released=tx.execute("UPDATE items SET state='released',detail='已人工解除占用，结果未确认',revision=revision+1 WHERE account=?1 AND id=?2 AND state='unknown' AND tracking=0",params![account,item])?;
            ensure!(released == 1, "仅可解除已结束跟踪的未确认任务");
            // 无法证明原目录已经创建，不放行依赖它的子项。
            tx.execute("WITH RECURSIVE affected(id) AS (SELECT ?2 UNION SELECT i.id FROM items i JOIN affected a ON i.parent=a.id WHERE i.account=?1)
                UPDATE items SET state='cancelled',control='cancel',detail='父项结果未确认，已停止',revision=revision+1
                WHERE account=?1 AND id IN affected AND state IN ('waiting','blocked','paused')",params![account,item])?;
            return Ok(());
        }
        Action::Forget => (
            "UPDATE items AS i SET tracking=0,revision=revision+1",
            " AND state='unknown'",
        ),
        Action::Clear => (
            "UPDATE items AS i SET tracking=0,revision=revision+1",
            " AND tracking=1 AND state='done'",
        ),
        _ => bail!("此操作不适用于传输任务"),
    };
    tx.execute(
        &format!("{}{filter}{}", update.0, update.1),
        params![account, job, item],
    )?;
    if action == Action::Retry {
        tx.execute("UPDATE jobs SET finished=NULL WHERE account=?1 AND background=0 AND EXISTS(SELECT 1 FROM items i WHERE i.account=jobs.account AND i.job=jobs.id AND i.state='waiting')", [account])?;
    }
    Ok(())
}
