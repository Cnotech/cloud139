use anyhow::{Context, Result, ensure};
use cloud139::Cloud139;
use rusqlite::{OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::atomic::Ordering};
use uuid::Uuid;

use super::{ConflictPreview, Preview, Queue, Step, control::control, insert_job, plan};
use crate::protocol::{
    Decision, Draft, Operation, Plan, PlanRow, RuleSpec, State, Status, Task, Write,
};
use crate::store::now;

impl Queue {
    pub(crate) async fn prepare(
        &self,
        account: &str,
        session: &str,
        cloud: Cloud139,
        draft: Draft,
    ) -> Result<Plan> {
        ensure!(!self.stopping.load(Ordering::Acquire), "服务正在停止");
        let rule = if let Operation::Sync(spec) = &draft.op {
            crate::sync::validate(&self.store, account, spec)?;
            Some(spec.clone())
        } else {
            None
        };
        let rows = plan::build(&self.guard, cloud.personal(), &draft).await?;
        self.retain_preview(account, session, rows, rule, None)
    }

    pub(crate) async fn prepare_conflict(
        &self,
        account: &str,
        session: &str,
        cloud: Cloud139,
        task: &str,
    ) -> Result<Plan> {
        ensure!(!self.stopping.load(Ordering::Acquire), "服务正在停止");
        let (step, raw_spec, task_revision, rule, rule_revision) = self.store.read(|conn| {
            let row = conn
                .query_row(
                    "
                SELECT i.step,r.definition,i.revision,r.id,r.revision
                FROM items i JOIN jobs j ON i.account=j.account AND i.job=j.id
                JOIN rules r ON r.account=j.account AND r.id=j.rule
                WHERE i.account=?1 AND i.id=?2 AND i.state='skipped' AND i.tracking=1",
                    params![account, task],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get(2)?,
                            row.get::<_, String>(3)?,
                            row.get(4)?,
                        ))
                    },
                )
                .optional()?
                .context("同步冲突不存在或已处理")?;
            Ok(row)
        })?;
        let step: Step = serde_json::from_str(&step)?;
        ensure!(
            !step.source.dir
                && step.note.as_deref().is_some_and(
                    |note| note.starts_with("目标已存在") || note.starts_with("目标端已变化")
                ),
            "该项没有可处理的同步冲突"
        );
        let spec: RuleSpec = serde_json::from_str(&raw_spec)?;
        let drive = cloud.personal();
        crate::sync::check_roots(&self.guard, drive, &step).await?;
        let rows = crate::sync::prepare(&self.guard, drive, &spec).await?;
        let (mut row, mut refreshed) = rows
            .into_iter()
            .find(|(_, current)| current.relative == step.relative)
            .context("冲突源已消失，请重新扫描规则")?;
        if refreshed.parent.is_some() && matches!(refreshed.op, Operation::Upload) {
            ensure!(refreshed.destination_id.is_some(), "请先完成目标父目录扫描");
        }
        refreshed.parent = None;
        row.note = format!(
            "原目标证据 {}，当前目标证据 {}，当前源摘要 {}",
            step.existing_hash.as_deref().unwrap_or("不可用"),
            refreshed.existing_hash.as_deref().unwrap_or("不可用"),
            refreshed.hash.as_deref().unwrap_or("不可用")
        );
        if row.choices.contains(&Decision::Overwrite) || row.choices.contains(&Decision::KeepBoth) {
            row.decision = Decision::Skip;
        }
        self.retain_preview(
            account,
            session,
            vec![(row, refreshed)],
            None,
            Some(ConflictPreview {
                task: task.into(),
                task_revision,
                rule,
                rule_revision,
            }),
        )
    }

    fn retain_preview(
        &self,
        account: &str,
        session: &str,
        rows: Vec<(PlanRow, Step)>,
        rule: Option<RuleSpec>,
        conflict: Option<ConflictPreview>,
    ) -> Result<Plan> {
        let id = Uuid::new_v4().to_string();
        let reply = Plan {
            id: id.clone(),
            rows: rows.iter().map(|(row, _)| row.clone()).collect(),
            summary: format!(
                "确认范围 {} 项，跳过 {} 项",
                rows.len(),
                rows.iter()
                    .filter(|(row, _)| row.decision == Decision::Skip)
                    .count()
            ),
        };
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("预览不可用"))?;
        runtime.plans.retain(|_, plan| {
            plan.expires >= now() && (plan.account != account || plan.session != session)
        });
        ensure!(runtime.plans.len() < 128, "活动预览过多，请稍后重试");
        runtime.plans.insert(
            id,
            Preview {
                account: account.into(),
                session: session.into(),
                expires: now() + 600,
                rows,
                rule,
                conflict,
            },
        );
        Ok(reply)
    }

    pub(crate) fn discard(&self, account: &str, session: &str, id: &str) -> Result<()> {
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("预览不可用"))?;
        if runtime
            .plans
            .get(id)
            .is_some_and(|plan| plan.account == account && plan.session == session)
        {
            runtime.plans.remove(id);
        }
        Ok(())
    }

    pub(crate) fn lookup(&self, account: &str, id: &str) -> Result<String> {
        self.store.read(|conn| {
            let job: String = conn
                .query_row(
                    "SELECT job FROM requests WHERE account=?1 AND id=?2",
                    params![account, id],
                    |row| row.get(0),
                )
                .optional()?
                .context("未查到已接收请求")?;
            receipt(conn, account, &job)
        })
    }

    pub(crate) fn write(
        &self,
        account: &str,
        session: &str,
        id: &str,
        write: Write,
    ) -> Result<String> {
        ensure!(!self.stopping.load(Ordering::Acquire), "服务正在停止");
        ensure!(!id.is_empty() && id.len() <= 128, "请求标识无效");
        let fingerprint = hex::encode(Sha256::digest(serde_json::to_vec(&write)?));
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("任务队列不可用"))?;
        let result = self.store.write(|tx| {
            let existing = tx
                .query_row(
                    "SELECT fingerprint, job FROM requests WHERE account=?1 AND id=?2",
                    params![account, id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()?;
            if let Some((original, job)) = existing {
                ensure!(original == fingerprint, "请求标识已对应其他操作");
                return receipt(tx, account, &job);
            }
            let (plan, result) = match &write {
                Write::Commit { plan, decisions } => {
                    let preview = runtime.plans.get(plan).context("预览不存在或已失效")?;
                    ensure!(
                        preview.account == account
                            && preview.session == session
                            && preview.expires >= now(),
                        "预览已失效"
                    );
                    let steps = decide(&preview.rows, decisions)?;
                    let job = if let Some(conflict) = &preview.conflict {
                        let valid: bool = tx.query_row("
                            SELECT EXISTS(
                                SELECT 1 FROM rules r JOIN jobs j ON j.account=r.account AND j.rule=r.id
                                JOIN items i ON i.account=j.account AND i.job=j.id
                                WHERE r.account=?1 AND r.id=?2 AND r.revision=?3 AND r.active_job IS NULL
                                  AND i.id=?4 AND i.revision=?5 AND i.state='skipped' AND i.tracking=1
                            )",
                            params![account, conflict.rule, conflict.rule_revision, conflict.task, conflict.task_revision],
                            |row| row.get(0))?;
                        ensure!(valid, "同步轮次或冲突已变化，请重新预览");
                        let job = insert_job(tx,account,Some(&conflict.rule),&steps)?;
                        tx.execute("UPDATE jobs SET conflict_item=?3 WHERE account=?1 AND id=?2", params![account,job,conflict.task])?;
                        tx.execute("UPDATE rules SET active_job=?3,revision=revision+1 WHERE account=?1 AND id=?2", params![account,conflict.rule,job])?;
                        if steps[0].decision == Decision::Skip && !steps[0].verified {
                            tx.execute("UPDATE items SET tracking=0,detail='用户已跳过同步冲突',revision=revision+1 WHERE account=?1 AND id=?2", params![account,conflict.task])?;
                        }
                        job
                    } else if let Some(spec) = &preview.rule {
                        crate::sync::validate_tx(tx, account, spec)?;
                        let rule = Uuid::new_v4().to_string();
                        let job = insert_job(tx, account, Some(&rule), &steps)?;
                        crate::sync::insert(
                            tx,
                            account,
                            &rule,
                            spec,
                            &job,
                            steps.first().context("同步计划没有根证据")?,
                        )?;
                        job
                    } else {
                        insert_job(tx, account, None, &steps)?
                    };
                    (Some(plan.as_str()), job)
                }
                Write::SetLimit { limit, revision } => {
                    ensure!(revision_of(tx)? == *revision, "设置已变化，请刷新");
                    ensure!((1..=16).contains(limit), "并行任务数必须是 1–16");
                    tx.execute(
                        "UPDATE service_settings SET parallelism=?1 WHERE id=1",
                        [limit],
                    )?;
                    (None, String::new())
                }
                Write::Control {
                    scope,
                    action,
                    revision,
                } => {
                    control(tx, account, scope, *action, *revision)?;
                    (None, String::new())
                }
            };
            tx.execute(
                "INSERT INTO requests(account,id,fingerprint,plan,job) VALUES (?1,?2,?3,?4,?5)",
                params![account, id, fingerprint, plan, result],
            )?;
            bump(tx)?;
            receipt(tx, account, &result)
        })?;
        if let Write::Commit { plan, .. } = write {
            runtime.plans.remove(&plan);
        }
        Ok(result)
    }

    pub(crate) fn state(&self, account: &str) -> Result<State> {
        let runtime = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("任务队列不可用"))?;
        self.store.read(|conn| {
            let mut query = conn.prepare(
                "
                SELECT i.id,i.job,j.rule,i.step,i.state,i.detail,i.actual,i.revision
                FROM items i JOIN jobs j ON j.account=i.account AND j.id=i.job
                WHERE i.account=?1 AND i.tracking=1 ORDER BY j.priority,i.priority",
            )?;
            let mut rows = query.query([account])?;
            let mut tasks = Vec::new();
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let step: Step = serde_json::from_str(&row.get::<_, String>(3)?)?;
                let status = status(&row.get::<_, String>(4)?);
                let bytes = runtime.active.get(&id).map_or_else(
                    || {
                        if status == Status::Done {
                            step.source.size.unwrap_or(0)
                        } else {
                            0
                        }
                    },
                    |progress| progress.0.load(Ordering::Relaxed),
                );
                let path = if step.source.dir && matches!(step.op, Operation::Upload) {
                    step.target.clone()
                } else {
                    row.get::<_, Option<String>>(6)?
                        .unwrap_or(step.target.clone())
                };
                tasks.push(Task {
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
                limit: conn.query_row(
                    "SELECT parallelism FROM service_settings WHERE id=1",
                    [],
                    |row| row.get(0),
                )?,
                revision: revision_of(conn)?,
                tasks,
                rules: crate::sync::rules(conn, account)?,
            })
        })
    }
}

fn decide(rows: &[(PlanRow, Step)], decisions: &[Decision]) -> Result<Vec<Step>> {
    ensure!(decisions.len() == rows.len(), "决策范围与预览不一致");
    let mut result: Vec<Step> = Vec::with_capacity(rows.len());
    let mut targets = std::collections::HashSet::new();
    for ((row, step), decision) in rows.iter().zip(decisions) {
        let mut step = step.clone();
        ensure!(
            row.choices
                .iter()
                .any(|choice| std::mem::discriminant(choice) == std::mem::discriminant(decision)),
            "存在未经预览的决策"
        );
        step.decision = decision.clone();
        step.note = Some(row.note.clone());
        if let Decision::Rename(name) = decision {
            plan::name_ok(name)?;
            ensure!(!step.source.dir, "目录改名需要重新预览");
            if matches!(step.op, Operation::Download) {
                plan::local_name(name)?;
                step.target = Path::new(&step.target)
                    .with_file_name(name)
                    .to_str()
                    .context("本地路径无效")?
                    .into();
            } else {
                step.target = plan::join(plan::parent(&step.target), name);
            }
        }
        if let Some(parent) = step.parent
            && result[parent].decision == Decision::Skip
        {
            step.decision = Decision::Skip;
            step.verified = false;
        }
        if step.decision != Decision::Skip && !step.target.is_empty() {
            let key = if matches!(step.op, Operation::Download) {
                plan::local_key(&step.target)
            } else {
                step.target.clone()
            };
            ensure!(targets.insert(key), "存在重复或冲突的目标");
        }
        result.push(step);
    }
    Ok(result)
}

pub(super) fn revision_of(conn: &rusqlite::Connection) -> Result<u64> {
    Ok(conn.query_row(
        "SELECT revision FROM service_settings WHERE id=1",
        [],
        |row| row.get(0),
    )?)
}

fn bump(tx: &Transaction<'_>) -> Result<()> {
    tx.execute(
        "UPDATE service_settings SET revision=revision+1 WHERE id=1",
        [],
    )?;
    Ok(())
}

fn receipt(conn: &rusqlite::Connection, account: &str, job: &str) -> Result<String> {
    if job.is_empty() {
        return Ok("操作已接收".into());
    }
    let exists: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM items WHERE account=?1 AND job=?2 AND (tracking=1 OR state='unknown'))", params![account, job], |row| row.get(0))?;
    Ok(if exists {
        format!("已接收批次 {job}")
    } else {
        format!("批次 {job} 的历史已清除")
    })
}

fn status(state: &str) -> Status {
    match state {
        "running" | "checking" => Status::Running,
        "paused" => Status::Paused,
        "failed" => Status::Failed,
        "unknown" | "recheck" => Status::Unknown,
        "done" => Status::Done,
        "cancelled" => Status::Cancelled,
        "skipped" | "blocked" => Status::Skipped,
        _ => Status::Waiting,
    }
}
