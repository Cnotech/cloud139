use crate::store::InvalidRecord;
use std::collections::HashMap;

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::{
    protocol::{Action, Decision, Rule, RuleSpec},
    queue::{Queue, Step, insert_job},
    store::now,
};

use super::prepare;

// 将已有周期和所有文件的候选时刻合并，只唤醒一次规则扫描。
fn schedule(tx: &Transaction<'_>, account: &str, rule: &str, job: &str) -> Result<()> {
    // 空计划及全部暂缓的轮次直接结束，避免后台空批次完成时使已打开的详情版本失效。
    tx.execute("UPDATE rules SET active_job=CASE WHEN EXISTS(
        SELECT 1 FROM items WHERE account=?1 AND job=?3 AND state='waiting') THEN ?3 END,
        last_success=CASE WHEN NOT EXISTS(SELECT 1 FROM items WHERE account=?1 AND job=?3 AND state!='done')
            THEN ?4 ELSE last_success END
        WHERE account=?1 AND id=?2",params![account,rule,job,now()])?;
    tx.execute(
        "UPDATE rules SET next_run=min(next_run,coalesce((
        SELECT min(retry_at) FROM items WHERE account=?1 AND job=?3 AND state='deferred'),next_run))
        WHERE account=?1 AND id=?2",
        params![account, rule, job],
    )?;
    Ok(())
}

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
    schedule(tx, account, rule, job)?;
    Ok(())
}

pub(crate) fn rules(conn: &Connection, account: &str) -> Result<Vec<Rule>> {
    let mut counts = conn.prepare(&format!(
        "SELECT i.state,count(*) FROM jobs j JOIN items i ON j.account=i.account AND j.id=i.job
        WHERE j.account=?1 AND j.rule=?2 AND j.background=0 AND {} GROUP BY i.state",
        super::ISSUE_SQL
    ))?;
    let mut delays = conn.prepare(
        "SELECT i.detail,count(*),min(i.retry_at)
        FROM items i JOIN jobs j ON i.account=j.account AND i.job=j.id
        WHERE j.account=?1 AND j.rule=?2 AND i.state='deferred' AND i.tracking=1 GROUP BY i.detail",
    )?;
    let mut query=conn.prepare("SELECT id,definition,enabled,active_job,last_success,revision,last_attempt,next_run,last_error FROM rules WHERE account=?1 ORDER BY rowid")?;
    let mut rows = query.query([account])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let active: Option<String> = row.get(3)?;
        let success: Option<i64> = row.get(4)?;
        let last_error: Option<String> = row.get(8)?;
        let mut breakdown = [0usize; 5];
        let mut delayed = [0usize; 3];
        let mut stable_at = None;
        let mut waiting = delays.query(params![account, row.get::<_, String>(0)?])?;
        while let Some(group) = waiting.next()? {
            let index = match group.get::<_, String>(0)?.as_str() {
                "文件被占用" => 0,
                "等待文件稳定" => {
                    stable_at = group.get(2)?;
                    1
                }
                _ => 2,
            };
            delayed[index] = group.get(1)?;
        }
        let mut grouped = counts.query(params![account, row.get::<_, String>(0)?])?;
        while let Some(group) = grouped.next()? {
            let index = match group.get::<_, String>(0)?.as_str() {
                "skipped" => 0,
                "failed" => 1,
                "unknown" => 2,
                "blocked" => 3,
                "deferred" => 4,
                _ => continue,
            };
            breakdown[index] = group.get(1)?;
        }
        let issues = breakdown.iter().sum::<usize>();
        let detail = if let Some(message) = &last_error {
            message.clone()
        } else if let Some(job) = active {
            format!("活动批次 {job}")
        } else if issues > 0 {
            format!("有 {issues} 项待处理")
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
            last_attempt: row.get(6)?,
            last_success: success,
            next_run: row.get(7)?,
            issues,
            breakdown,
            delayed,
            stable_at,
            last_error,
            id: row.get(0)?,
            spec: InvalidRecord::RULE.read(row, 1)?,
            paused: row.get::<_, i64>(2)? == 0,
            detail,
            revision: row.get(5)?,
        });
    }
    Ok(result)
}

// 保存配置不提交预览中的传输。到期后调度器按新定义重新核对两端。
pub(crate) fn edit(
    tx: &Transaction<'_>,
    account: &str,
    rule: &str,
    revision: u64,
    spec: &RuleSpec,
    preview: Option<&Step>,
) -> Result<()> {
    let (raw,current,mut local_id,mut cloud_id,next,attempt)=tx.query_row(
        "SELECT definition,revision,local_id,cloud_id,next_run,last_attempt FROM rules WHERE account=?1 AND id=?2",
        params![account,rule],|r|Ok((r.get::<_,String>(0)?,r.get::<_,u64>(1)?,r.get::<_,Option<String>>(2)?,
            r.get::<_,Option<String>>(3)?,r.get::<_,i64>(4)?,r.get::<_,Option<i64>>(5)?))
    ).optional()?.context("同步规则已删除")?;
    ensure!(current == revision, "规则已变化，请核对最新配置后重试");
    ensure!(
        !spec.name.trim().is_empty() && spec.interval_minutes > 0,
        "请检查规则名称和运行间隔"
    );
    let old: RuleSpec = InvalidRecord::RULE.decode(&raw)?;
    let roots = !old.same_roots(spec);
    let scope = roots || old.excludes != spec.excludes;
    if !old.same_scan(spec) {
        let first = preview.context("修改同步范围或稳定期需要重新预览")?;
        super::validate_scope(tx, account, spec, Some(rule))?;
        ensure!(
            first.root_local_id.is_some() && first.root_cloud_id.is_some(),
            "缺少同步根证据"
        );
        ensure!(
            (old.local != spec.local || first.root_local_id == local_id)
                && (old.cloud != spec.cloud || first.root_cloud_id == cloud_id),
            "同步根目录身份已变化，请核实目录"
        );
        ensure!(
            Some(super::local_identity(std::path::Path::new(&spec.local))?) == first.root_local_id,
            "本地目录在预览后已变化"
        );
        local_id.clone_from(&first.root_local_id);
        cloud_id.clone_from(&first.root_cloud_id);
    }
    if scope {
        let held:bool=tx.query_row("SELECT EXISTS(
            SELECT 1 FROM items i JOIN jobs j ON i.account=j.account AND i.job=j.id
            WHERE j.account=?1 AND j.rule=?2 AND i.state IN ('waiting','running','checking','recheck','paused','unknown'))",
            params![account,rule],|r|r.get(0))?;
        ensure!(
            !held,
            "请先结束或核查原规则的任务，再修改目录、方向或排除范围"
        );
        // 旧范围的失败重试和冲突操作不能继续写入旧目录。保留历史，不继承覆盖授权。
        tx.execute(
            "UPDATE items SET state='cancelled',detail='同步范围已更改',revision=revision+1
            WHERE account=?1 AND state IN ('failed','blocked','skipped')
            AND job IN (SELECT id FROM jobs WHERE account=?1 AND rule=?2)",
            params![account, rule],
        )?;
        retire(tx, account, rule)?;
        if roots {
            tx.execute(
                "DELETE FROM baselines WHERE account=?1 AND rule=?2",
                params![account, rule],
            )?;
        }
    }
    let now = now();
    let interval = i64::from(spec.interval_minutes) * 60;
    let changed_interval = old.interval_minutes != spec.interval_minutes;
    let changed_age = old.stable_for != spec.stable_for;
    let next_run = if changed_interval || scope || changed_age {
        let delta = i64::from(spec.stable_for) - i64::from(old.stable_for);
        if changed_age && !scope {
            // 保留真实到期点，即使已经过去。暂停期间反复调短、调长也不会重置计时。
            tx.execute(
                "UPDATE items SET retry_at=retry_at+?3
                WHERE account=?1 AND state='deferred' AND detail='等待文件稳定'
                AND job IN (SELECT id FROM jobs WHERE account=?1 AND rule=?2)",
                params![account, rule, delta],
            )?;
        }
        let (retry, previous_stable): (Option<i64>, Option<i64>) = tx.query_row(
            "SELECT min(i.retry_at), min(CASE WHEN i.detail='等待文件稳定' THEN i.retry_at-?3 END)
            FROM items i JOIN jobs j ON i.account=j.account AND i.job=j.id
            WHERE i.account=?1 AND j.rule=?2 AND i.state='deferred'",
            params![account, rule, delta],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let normal = if changed_interval || scope {
            now + interval
        } else if previous_stable == Some(next) {
            // 旧的稳定期复查占用了下次调度时刻，恢复普通周期后再取最早到期项。
            attempt.unwrap_or(now) + interval
        } else {
            // 运行计划可能刚被编辑过，不能从更早的上次执行重新计时。
            next
        };
        retry.map_or(normal, |t| t.min(normal))
    } else {
        next
    };
    tx.execute("UPDATE rules SET definition=?3,revision=revision+1,next_run=CASE WHEN pending=1 THEN ?4 ELSE ?5 END,
        local_id=?6,cloud_id=?7,
        active_job=CASE WHEN ?8 THEN NULL ELSE active_job END,
        last_error=CASE WHEN ?8 THEN NULL ELSE last_error END,
        last_success=CASE WHEN ?9 THEN NULL ELSE last_success END,
        last_attempt=CASE WHEN ?9 THEN NULL ELSE last_attempt END
        WHERE account=?1 AND id=?2",params![account,rule,serde_json::to_string(spec)?,now,next_run,local_id,cloud_id,scope,roots])?;
    Ok(())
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
                retire(tx, account, rule)?;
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

fn retire(tx: &Transaction<'_>, account: &str, rule: &str) -> Result<()> {
    tx.execute("UPDATE items SET tracking=0,state='cancelled',revision=revision+1 WHERE account=?1 AND state='deferred'
        AND job IN (SELECT id FROM jobs WHERE account=?1 AND rule=?2)",params![account,rule])?;
    Ok(())
}

pub(crate) async fn tick(queue: &Queue, account: &str, client: cloud139::Cloud139) -> Result<()> {
    let due = queue.store.write(|tx| {
        tx.execute("UPDATE rules SET last_success=CASE WHEN NOT EXISTS(
            SELECT 1 FROM items WHERE account=rules.account AND job=rules.active_job AND state IN ('failed','cancelled','unknown','skipped','blocked','released','deferred')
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
    let spec: RuleSpec = InvalidRecord::RULE.decode(&raw)?;
    let scan = prepare(queue, client.personal(), &spec).await;
    if !queue.accepting(account) {
        return Ok(());
    }
    let mut enqueued = false;
    queue.store.write(|tx| {
        let problem = match &scan {
            Err(_) if super::local_identity(std::path::Path::new(&spec.local)).is_err() => Some("扫描失败：本地根目录不可用，请检查挂载和权限"),
            Err(_) => Some("扫描失败：无法完整读取两端，请检查网络、云端目录和访问权限"),
            Ok(rows) if !rows.first().is_some_and(|(_,step)| step.root_local_id == local_id && step.root_cloud_id == cloud_id) => Some("扫描停止：同步根目录身份已变化，请核实挂载和目录"),
            Ok(_) => None,
        };
        let current = tx.execute("UPDATE rules SET last_attempt=?4,next_run=?5,pending=0,last_error=?6,revision=revision+1 WHERE account=?1 AND id=?2 AND revision=?3 AND enabled=1 AND active_job IS NULL",
            params![account,id,revision,now(),now()+i64::from(spec.interval_minutes)*60,problem])?;
        if current != 1 || problem.is_some() { return Ok(()); }
        let rows = scan?;
        let mut baselines = HashMap::<String,(String,String)>::new();
        let mut query = tx.prepare("SELECT path,source,destination FROM baselines WHERE account=?1 AND rule=?2")?;
        for row in query.query_map(params![account,id], |row| Ok((row.get(0)?,(row.get(1)?,row.get(2)?))))? {
            let (path, source) = row?;
            baselines.insert(path,source);
        }
        let mut prior=HashMap::new();
        let mut held=std::collections::HashSet::new();
        let mut q=tx.prepare("SELECT json_extract(i.step,'$.relative'),i.state,i.checks FROM items i
            JOIN jobs j ON i.account=j.account AND i.job=j.id
            WHERE i.account=?1 AND j.rule=?2 AND i.state IN ('deferred','unknown')")?;
        let mut records=q.query(params![account,id])?;
        while let Some(item)=records.next()?{
            let Some(path)=item.get::<_,Option<String>>(0)? else{continue;};
            if item.get::<_,String>(1)?=="unknown"{held.insert(path);}
            else{prior.insert(path,item.get::<_,u32>(2)?);}
        }
        let mut steps: Vec<Step> = Vec::new();
        for (row, mut step) in rows {
            step.decision = row.decision;
            step.note = Some(row.note);
            if let Some(check)=&mut step.local_check && let Some(rounds)=step.relative.as_ref().and_then(|p|prior.get(p)){
                check.rounds=rounds.saturating_add(u32::from(check.delay.is_some()));
            }
            if step.delay().is_none() && !step.source.dir && !step.verified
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
        let steps=changed_steps(steps,&baselines,&held);
        if steps.is_empty() {
            retire(tx,account,&id)?;
            if !held.is_empty(){return Ok(());}
            tx.execute("UPDATE rules SET last_success=?3 WHERE account=?1 AND id=?2",params![account,id,now()])?;
            return Ok(());
        }
        if crate::queue::plan::check_downloads(&steps).is_err() {
            tx.execute("UPDATE rules SET last_error='下载前检查失败，请检查剩余空间和目标目录' WHERE account=?1 AND id=?2",params![account,id])?;
            return Ok(());
        }
        retire(tx,account,&id)?;
        let job = insert_job(tx, account, Some(&id), &steps)?;
        schedule(tx,account,&id,&job)?;
        enqueued = true;

        Ok(())
    })?;
    if enqueued {
        queue.wake.notify_one();
    }
    Ok(())
}

// 周期扫描仅跳过已与基线、目标身份和两端摘要一致的文件，不用扫描结果推进基线。
// 保留发生变化的条目的祖先，并将依赖下标映射到精简后的批次。
fn changed_steps(
    steps: Vec<Step>,
    baselines: &HashMap<String, (String, String)>,
    held: &std::collections::HashSet<String>,
) -> Vec<Step> {
    let mut keep = vec![false; steps.len()];
    for (i, step) in steps.iter().enumerate().rev() {
        if step.relative.as_ref().is_some_and(|p| held.contains(p)) {
            continue;
        }
        let unchanged = if step.source.dir {
            step.relative.as_deref() == Some("")
                || (step.existing_id.is_some() && step.decision == Decision::Apply)
        } else {
            step.verified
                && step
                    .relative
                    .as_ref()
                    .and_then(|p| baselines.get(p))
                    .is_some_and(|(hash, id)| {
                        step.hash.as_ref() == Some(hash)
                            && step.existing_hash.as_ref() == Some(hash)
                            && step.existing_id.as_ref() == Some(id)
                    })
        };
        keep[i] |= !unchanged;
        if keep[i]
            && let Some(parent) = step.parent
        {
            keep[parent] = true;
        }
    }
    let mut mapped = vec![0; steps.len()];
    let mut result = Vec::new();
    for (i, mut step) in steps.into_iter().enumerate() {
        if keep[i] {
            step.parent = step.parent.map(|p| mapped[p]);
            mapped[i] = result.len();
            result.push(step);
        }
    }
    result
}
