use crate::store::InvalidRecord;
use anyhow::{Context, Result, ensure};
use cloud139::Cloud139;
use rusqlite::{OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::atomic::Ordering};
use uuid::Uuid;

use super::{
    ConflictPreview, Preview, Queue, Step, WriteReceipt, control::control, insert_job, plan,
};
use crate::protocol::{
    Decision, Draft, Operation, PLAN_PAGE, Plan, PlanKind, PlanMetric, PlanRow, RuleSpec, Write,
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
        ensure!(
            draft.op != Operation::SaveShare
                && !draft.sources.iter().any(|v| v.id.starts_with("share:")),
            "请重新打开分享并核对来源"
        );
        let rule = if let Operation::Sync(spec) = &draft.op {
            crate::sync::validate(&self.store, account, spec)?;
            Some(spec.clone())
        } else {
            None
        };
        let rows = plan::build(self, cloud.personal(), &draft).await?;
        self.retain_preview(account, session, rows, rule, None, None, None)
    }

    pub(crate) async fn prepare_share(
        &self,
        account: &str,
        session: &str,
        cloud: Cloud139,
        draft: Draft,
        access: crate::protocol::share::Access,
    ) -> Result<Plan> {
        ensure!(!self.stopping.load(Ordering::Acquire), "服务正在停止");
        ensure!(
            matches!(draft.op, Operation::SaveShare | Operation::Download),
            "无效的分享操作"
        );
        let link = cloud139::share::ShareLink::parse(&access.input, access.code.as_deref())?;
        let rows =
            plan::build_with_access(self, cloud.personal(), &draft, None, Some(&link)).await?;
        self.retain_preview(account, session, rows, None, None, None, Some(link))
    }

    pub(crate) async fn prepare_rule_edit(
        &self,
        account: &str,
        session: &str,
        cloud: Cloud139,
        id: String,
        spec: RuleSpec,
    ) -> Result<Plan> {
        self.store.read(|conn| {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM rules WHERE account=?1 AND id=?2)",
                params![account, id],
                |r| r.get(0),
            )?;
            ensure!(exists, "同步规则已删除");
            crate::sync::validate_scope(conn, account, &spec, Some(&id))
        })?;
        let rows = crate::sync::prepare(self, cloud.personal(), &spec).await?;
        self.retain_preview(account, session, rows, Some(spec), None, Some(id), None)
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
                WHERE i.account=?1 AND i.id=?2 AND i.state='skipped' AND i.tracking=1
                  AND (i.detail LIKE '目标已存在%' OR i.detail LIKE '目标端已变化%')",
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
        let step: Step = InvalidRecord::TASK.decode(&step)?;
        ensure!(!step.source.dir, "该项没有可处理的同步冲突");
        let spec: RuleSpec = InvalidRecord::RULE.decode(&raw_spec)?;
        let drive = cloud.personal();
        crate::sync::check_roots(&self.guard, drive, &step).await?;
        let rows = crate::sync::prepare(self, drive, &spec).await?;
        let (mut row, mut refreshed) = rows
            .into_iter()
            .find(|(_, current)| current.relative == step.relative)
            .context("冲突源已消失，请重新扫描规则")?;
        if refreshed.parent.is_some() && matches!(refreshed.op, Operation::Upload) {
            ensure!(refreshed.destination_id.is_some(), "请先完成目标父目录扫描");
        }
        ensure!(
            refreshed.delay().is_none(),
            "文件仍被占用或未稳定，请稍后复查"
        );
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
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn retain_preview(
        &self,
        account: &str,
        session: &str,
        rows: Vec<(PlanRow, Step)>,
        rule: Option<RuleSpec>,
        conflict: Option<ConflictPreview>,
        editing: Option<String>,
        share: Option<cloud139::share::ShareLink>,
    ) -> Result<Plan> {
        let id = Uuid::new_v4().to_string();
        let reply = Plan {
            id: id.clone(),
            rows: rows
                .iter()
                .take(PLAN_PAGE)
                .map(|(row, _)| row.clone())
                .collect(),
            offset: 0,
            available: rows.first().and_then(|(_, s)| {
                if !matches!(s.op, Operation::Download) {
                    return None;
                }
                fs2::available_space(s.root_local.as_ref()?).ok()
            }),
            metrics: rows
                .iter()
                .map(|(row, step)| {
                    let kind = if step.delay().is_some() {
                        PlanKind::Deferred
                    } else if step.relative.as_deref() == Some("") {
                        PlanKind::Empty
                    } else if !row.source.dir {
                        PlanKind::File
                    } else if step.existing_id.is_some() && row.choices.contains(&Decision::Apply) {
                        PlanKind::Merge
                    } else {
                        PlanKind::Directory
                    };
                    PlanMetric {
                        decision: row.decision.clone(),
                        parent: step.parent,
                        size: row.source.size,
                        kind,
                        conflict: !matches!(kind, PlanKind::Deferred | PlanKind::Empty)
                            && !step.verified
                            && row.decision == Decision::Skip
                            && row.note != "排除项",
                    }
                })
                .collect(),
            summary: {
                let skipped = rows
                    .iter()
                    .filter(|(row, _)| row.decision == Decision::Skip)
                    .count();
                let mut summary = format!("确认范围 {} 项", rows.len());
                if skipped > 0 {
                    summary.push_str(&format!("，跳过 {skipped} 项"));
                }
                summary
            },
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
                share,
                account: account.into(),
                session: session.into(),
                expires: now() + 600,
                rows,
                rule,
                conflict,
                editing,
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

    pub(crate) fn lookup(&self, account: &str, id: &str) -> Result<WriteReceipt> {
        self.store.read(|conn| {
            let job = request_job(conn, account, id)?;
            receipt(conn, account, &job)
        })
    }

    pub(crate) fn write(
        &self,
        account: &str,
        session: &str,
        id: &str,
        write: Write,
    ) -> Result<WriteReceipt> {
        ensure!(!self.stopping.load(Ordering::Acquire), "服务正在停止");
        ensure!(!id.is_empty() && id.len() <= 128, "请求标识无效");
        let fingerprint = hex::encode(Sha256::digest(serde_json::to_vec(&write)?));
        let mut runtime = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("任务队列不可用"))?;
        let mut auth = None;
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
                Write::RecheckBackground { job } => {
                    super::background::recheck(tx,account,job)?;
                    (None,job.clone())
                }
                Write::ClearBackground { jobs } => {
                    super::background::clear(tx,account,jobs)?;
                    (None,String::new())
                }
                Write::Rename { source, name } => {
                    let step = plan::rename(source, name)?;
                    (None, insert_job(tx, account, None, &[step])?)
                }
                Write::Commit { plan, decisions } | Write::CreateRule { plan, decisions, .. } => {
                    let preview = runtime.plans.get(plan).context("预览不存在或已失效")?;
                    ensure!(
                        preview.account == account
                            && preview.session == session
                            && preview.expires >= now(),
                        "预览已失效"
                    );
                    ensure!(preview.editing.is_none(),"编辑预览只能用于修改原规则");
                    if matches!(write, Write::CreateRule { .. }) {
                        ensure!(preview.rule.is_some() && preview.conflict.is_none(), "需要新建规则预览");
                    }
                    let steps = decide(&preview.rows, decisions)?;
                    if steps.first().is_some_and(|step| step.op == Operation::Purge) {
                        // 未确认的回收站操作仍占用原条目，不能让新弹窗无限排队或重复删除。
                        let mut query = tx.prepare("SELECT json_extract(step,'$.source.id') FROM items
                            WHERE account=?1 AND state IN ('waiting','running','checking','recheck','unknown','paused')
                            AND json_extract(step,'$.op') IN ('Restore','Purge')")?;
                        let held = query.query_map([account], |row| row.get::<_, String>(0))?
                            .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
                        ensure!(!steps.iter().any(|step| held.contains(&step.source.id)), "所选条目仍有操作未完成或结果未确认，请先核对回收站");
                    }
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
                        // 只允许改名和周期复用已核实的范围，目录、方向、排除项来自服务端预览。
                        let mut settings = spec.clone();
                        if let Write::CreateRule { name, interval_minutes, .. } = &write {
                            settings.name.clone_from(name);
                            settings.interval_minutes = *interval_minutes;
                        }
                        let spec = &settings;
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
                    auth=preview.share.clone().map(|link|(job.clone(),link));
                    (Some(plan.as_str()), job)
                }
                Write::EditRule{id,revision,spec,plan}=>{
                    let first=if let Some(plan)=plan{
                        let preview=runtime.plans.get(plan).context("编辑预览已失效，请重新检查")?;
                        ensure!(preview.account==account && preview.session==session && preview.expires>=now()
                            && preview.editing.as_ref()==Some(id) && preview.rule.as_ref().is_some_and(|r|r.same_scan(spec)),
                            "编辑预览已失效，请重新检查");
                        Some(&preview.rows.first().context("缺少同步根证据")?.1)
                    }else{None};
                    crate::sync::edit(tx,account,id,*revision,spec,first)?;
                    (plan.as_deref(),String::new())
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
        if let Some((job, link)) = auth {
            runtime.shares.insert(job, link);
        }
        if let Write::Commit { plan, .. }
        | Write::CreateRule { plan, .. }
        | Write::EditRule {
            plan: Some(plan), ..
        } = write
        {
            runtime.plans.remove(&plan);
        }
        self.wake.notify_one();
        Ok(result)
    }

    pub(crate) fn preview_page(
        &self,
        account: &str,
        session: &str,
        id: &str,
        offset: usize,
    ) -> Result<Vec<PlanRow>> {
        let runtime = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("预览不可用"))?;
        let preview = runtime.plans.get(id).context("预览已失效")?;
        ensure!(
            preview.account == account && preview.session == session && preview.expires >= now(),
            "预览已失效"
        );
        ensure!(
            offset < preview.rows.len() && offset.is_multiple_of(PLAN_PAGE),
            "预览页无效"
        );
        Ok(preview.rows[offset..]
            .iter()
            .take(PLAN_PAGE)
            .map(|(row, _)| row.clone())
            .collect())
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
    plan::check_downloads(&result)?;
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

fn request_job(conn: &rusqlite::Connection, account: &str, id: &str) -> Result<String> {
    conn.query_row(
        "SELECT job FROM requests WHERE account=?1 AND id=?2",
        params![account, id],
        |row| row.get(0),
    )
    .optional()?
    .context("未查到已接收请求")
}

fn receipt(conn: &rusqlite::Connection, account: &str, job: &str) -> Result<WriteReceipt> {
    if job.is_empty() {
        return Ok(WriteReceipt::Message("操作已接收".into()));
    }
    let background: Option<bool> = conn.query_row(
        "SELECT background=1 FROM jobs WHERE account=?1 AND id=?2 AND background!=2
         AND EXISTS (SELECT 1 FROM items WHERE account=?1 AND job=?2 AND (tracking=1 OR state IN ('unknown','released')))",
        params![account,job], |row| row.get(0)).optional()?;
    Ok(match background {
        Some(true) => WriteReceipt::Background(job.to_owned()),
        Some(false) => WriteReceipt::Message(format!("已接收批次 {job}")),
        None => WriteReceipt::Message(format!("批次 {job} 的历史已清除")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{protocol::Item, queue::tests::fixture};
    #[test]
    fn preview_is_session_bound_and_checks_all_final_downloads() -> Result<()> {
        let (temp, queue) = fixture();
        let mut rows = Vec::new();
        for n in 0..=PLAN_PAGE {
            let target = temp
                .path()
                .join(format!("{n}.txt"))
                .to_string_lossy()
                .into_owned();
            let source = Item {
                name: format!("{n}.txt"),
                size: Some(u64::MAX),
                ..Default::default()
            };
            let mut step = plan::basic(Operation::Download, source.clone(), target.clone(), None);
            step.root_local = Some(temp.path().to_owned());
            rows.push((
                PlanRow {
                    source,
                    target,
                    note: "目标已存在".into(),
                    decision: Decision::Skip,
                    choices: vec![
                        Decision::Skip,
                        Decision::Overwrite,
                        Decision::Rename(String::new()),
                    ],
                },
                step,
            ));
        }
        let plan = queue.retain_preview("a", "session", rows, None, None, None, None)?;
        assert_eq!(plan.rows.len(), PLAN_PAGE);
        assert_eq!(plan.metrics.len(), PLAN_PAGE + 1);
        assert!(plan.available.is_some());
        assert!(
            queue
                .preview_page("a", "other", &plan.id, PLAN_PAGE)
                .is_err()
        );
        assert_eq!(
            queue
                .preview_page("a", "session", &plan.id, PLAN_PAGE)?
                .len(),
            1
        );
        for (key, decision) in [
            ("另存", Decision::Rename("new".into())),
            ("替换", Decision::Overwrite),
        ] {
            let mut decisions = vec![Decision::Skip; PLAN_PAGE + 1];
            decisions[PLAN_PAGE] = decision;
            let result = queue.write(
                "a",
                "session",
                key,
                Write::Commit {
                    plan: plan.id.clone(),
                    decisions,
                },
            );
            assert!(result.unwrap_err().to_string().contains("空间不足"));
            assert!(queue.state_for_test("a")?.tasks.is_empty());
        }
        queue.write(
            "a",
            "session",
            "跳过",
            Write::Commit {
                plan: plan.id,
                decisions: vec![Decision::Skip; PLAN_PAGE + 1],
            },
        )?;
        assert!(queue.state_for_test("a")?.totals.more);
        Ok(())
    }
}
