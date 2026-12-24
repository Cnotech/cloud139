use std::collections::HashMap;

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::{
    protocol::{Action, Decision, Rule, RuleSpec},
    queue::{Queue, Step, insert_job},
    store::now,
};

use super::prepare;

pub(crate) fn insert(
    tx: &Transaction<'_>,
    account: &str,
    rule: &str,
    spec: &RuleSpec,
    job: &str,
    first: &Step,
) -> Result<()> {
    tx.execute("INSERT INTO rules(account,id,version,definition,next_run,last_attempt,active_job,local_id,cloud_id)
        VALUES (?1,?2,1,?3,?4,?5,?6,?7,?8)",
        params![account, rule, serde_json::to_string(spec)?, now()+i64::from(spec.interval_minutes)*60, now(), job, first.root_local_id, first.root_cloud_id])?;
    Ok(())
}

pub(crate) fn rules(conn: &Connection, account: &str) -> Result<Vec<Rule>> {
    let mut query = conn.prepare("SELECT id,definition,enabled,active_job,last_success,revision FROM rules WHERE account=?1 ORDER BY rowid")?;
    let mut rows = query.query([account])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let active: Option<String> = row.get(3)?;
        let success: Option<i64> = row.get(4)?;
        let detail = if let Some(job) = active {
            format!("活动批次 {job}")
        } else if let Some(success) = success {
            format!(
                "最近确认成功 {}",
                chrono::DateTime::from_timestamp(success, 0)
                    .map(|time| time.to_rfc3339())
                    .unwrap_or_default()
            )
        } else {
            "等待扫描或核查".into()
        };
        result.push(Rule {
            id: row.get(0)?,
            spec: serde_json::from_str(&row.get::<_, String>(1)?)?,
            paused: row.get::<_, i64>(2)? == 0,
            detail,
            revision: row.get(5)?,
        });
    }
    Ok(result)
}

pub(crate) fn control(
    tx: &Transaction<'_>,
    account: &str,
    rule: &str,
    action: Action,
    revision: u64,
) -> Result<()> {
    let (current, active, enabled): (u64, Option<String>, bool) = tx
        .query_row(
            "SELECT revision,active_job,enabled FROM rules WHERE account=?1 AND id=?2",
            params![account, rule],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
        .context("规则已不存在")?;
    ensure!(current == revision, "规则已变化，请刷新");
    match action {
        Action::Pause | Action::Delete => {
            if let Some(job) = active {
                tx.execute("UPDATE items SET control='cancel',state=CASE WHEN state IN ('waiting','paused') THEN 'cancelled' ELSE state END,revision=revision+1 WHERE account=?1 AND job=?2 AND state IN ('running','waiting','paused')",
                    params![account, job])?;
            }
            if action == Action::Delete {
                tx.execute(
                    "DELETE FROM rules WHERE account=?1 AND id=?2",
                    params![account, rule],
                )?;
            } else {
                tx.execute(
                    "UPDATE rules SET enabled=0,revision=revision+1 WHERE account=?1 AND id=?2",
                    params![account, rule],
                )?;
            }
        }
        Action::Resume => {
            tx.execute("UPDATE rules SET enabled=1,next_run=?3,pending=1,revision=revision+1 WHERE account=?1 AND id=?2", params![account,rule,now()])?;
        }
        Action::RunNow => {
            ensure!(enabled, "请先恢复规则");
            tx.execute("UPDATE rules SET next_run=?3,pending=1,revision=revision+1 WHERE account=?1 AND id=?2", params![account,rule,now()])?;
        }
        _ => bail!("此操作不适用于同步规则"),
    }
    Ok(())
}

pub(crate) async fn tick(queue: &Queue, account: &str, client: cloud139::Cloud139) -> Result<()> {
    let due = queue.store.write(|tx| {
        tx.execute("UPDATE rules SET last_success=CASE WHEN NOT EXISTS(
            SELECT 1 FROM items WHERE account=rules.account AND job=rules.active_job AND state IN ('failed','cancelled','unknown','skipped')
            ) THEN ?2 ELSE last_success END, active_job=NULL, revision=revision+1
            WHERE account=?1 AND active_job IS NOT NULL AND NOT EXISTS(
            SELECT 1 FROM items WHERE account=rules.account AND job=rules.active_job AND state IN ('waiting','running','checking','recheck','paused'))", params![account, now()])?;
        let mut query = tx.prepare("SELECT id,revision,definition,local_id,cloud_id FROM rules WHERE account=?1 AND enabled=1 AND active_job IS NULL AND (next_run<=?2 OR pending=1) ORDER BY next_run LIMIT 1")?;
        let due = query.query_row(params![account,now()], |row| Ok((row.get::<_,String>(0)?,row.get::<_,u64>(1)?,row.get::<_,String>(2)?,row.get::<_,Option<String>>(3)?,row.get::<_,Option<String>>(4)?))).optional()?;
        Ok(due)
    })?;
    let Some((id, revision, raw, local_id, cloud_id)) = due else {
        return Ok(());
    };
    let spec: RuleSpec = serde_json::from_str(&raw)?;
    let scan = prepare(queue.guard(), client.personal(), &spec).await;
    if !queue.accepting(account) {
        return Ok(());
    }
    queue.store.write(|tx| {
        let current = tx.execute("UPDATE rules SET last_attempt=?4,next_run=?5,pending=0,revision=revision+1 WHERE account=?1 AND id=?2 AND revision=?3 AND enabled=1 AND active_job IS NULL",
            params![account,id,revision,now(),now()+i64::from(spec.interval_minutes)*60])?;
        if current != 1 { return Ok(()); }
        let Ok(rows) = scan else { return Ok(()); };
        if !rows.first().is_some_and(|(_,step)| step.root_local_id == local_id && step.root_cloud_id == cloud_id) { return Ok(()); }
        let mut baselines = HashMap::<String,(String,String)>::new();
        let mut query = tx.prepare("SELECT path,source,destination FROM baselines WHERE account=?1 AND rule=?2")?;
        for row in query.query_map(params![account,id], |row| Ok((row.get(0)?,(row.get(1)?,row.get(2)?))))? {
            let (path, source) = row?;
            baselines.insert(path,source);
        }
        let mut steps: Vec<Step> = Vec::new();
        for (row, mut step) in rows {
            step.decision = row.decision;
            step.note = Some(row.note);
            if !step.source.dir && !step.verified
                && let Some((base, destination)) = step.relative.as_ref().and_then(|path| baselines.get(path))
            {
                if step.existing_id.as_ref() == Some(destination)
                    && step.existing_hash.as_ref() == Some(base)
                    && step.hash.as_ref().is_some_and(|hash| hash != base)
                    && row.choices.contains(&Decision::Overwrite)
                {
                    step.decision = Decision::Overwrite;
                    step.note = Some("源内容已变化，目标仍匹配最近基线".into());
                } else {
                    step.decision = Decision::Skip;
                    step.note = Some("目标端已变化或证据不足，已保留两端文件".into());
                }
            }
            if let Some(parent) = step.parent
                && steps[parent].decision == Decision::Skip
            {
                step.decision = Decision::Skip;
                step.verified = false;
            }
            steps.push(step);
        }
        let job = insert_job(tx, account, Some(&id), &steps)?;
        tx.execute("UPDATE rules SET active_job=?3 WHERE account=?1 AND id=?2", params![account,id,job])?;
        Ok(())
    })
}
