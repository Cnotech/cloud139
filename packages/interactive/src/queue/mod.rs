use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::Result;
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    paths::Guard,
    protocol::{Decision, Item, Operation, PlanRow, RuleSpec},
    store::{Store, now},
};

mod background;
mod batch;
mod control;
mod execute;
mod journal;
mod location;
pub(crate) mod plan;
mod plan_read;
mod record;
mod recover;
mod request;
mod scheduler;
mod share;
mod snapshot;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WriteReceipt {
    Message(String),
    Background(String),
}

#[derive(Clone)]
pub(crate) struct Queue {
    pub(crate) store: Store,
    pub(crate) versions: cloud139::FileVersionCache,
    guard: Guard,
    runtime: Arc<Mutex<Runtime>>,
    stopping: Arc<AtomicBool>,
    pub(crate) wake: Arc<tokio::sync::Notify>,
}
#[derive(Default)]
struct Runtime {
    plans: HashMap<String, Preview>,
    // 授权只随当前账号的未完成任务保存在内存中。
    shares: HashMap<String, cloud139::share::ShareLink>,
    active_account: Option<String>,
    active: HashMap<String, Arc<Progress>>,
    jobs: tokio::task::JoinSet<()>,
    background: tokio::task::JoinSet<()>,
    last_sync: bool,
    scan: Option<tokio::task::JoinHandle<()>>,
}
#[derive(Default)]
struct Progress(std::sync::atomic::AtomicU64);

#[derive(Clone)]
struct Preview {
    share: Option<cloud139::share::ShareLink>,
    account: String,
    session: String,
    expires: i64,
    rows: Vec<(PlanRow, Step)>,
    rule: Option<RuleSpec>,
    editing: Option<String>,
    conflict: Option<ConflictPreview>,
}

#[derive(Clone)]
struct ConflictPreview {
    task: String,
    task_revision: u64,
    rule: String,
    rule_revision: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Step {
    #[serde(default)]
    pub(crate) shared: bool,
    pub(crate) op: Operation,
    pub(crate) source: Item,
    pub(crate) target: String,
    pub(crate) parent: Option<usize>,
    pub(crate) decision: Decision,
    pub(crate) hash: Option<String>,
    pub(crate) destination_id: Option<String>,
    pub(crate) existing_id: Option<String>,
    pub(crate) existing_hash: Option<String>,
    pub(crate) root_local: Option<PathBuf>,
    pub(crate) root_cloud: Option<String>,
    pub(crate) root_cloud_id: Option<String>,
    pub(crate) root_local_id: Option<String>,
    pub(crate) relative: Option<String>,
    pub(crate) local_check: Option<crate::sync::stability::LocalCheck>,
    pub(crate) verified: bool,
    pub(crate) note: Option<String>,
}

#[derive(Clone)]
struct Work {
    background: bool,
    job: String,
    id: String,
    rule: Option<String>,
    step: Step,
    state: String,
    attempt: i64,
}

impl Queue {
    pub(crate) fn open(db: &Path, guard: Guard) -> Result<Self> {
        let store = Store::open(db)?;
        store.write(|tx| {
            tx.execute_batch("
                UPDATE items SET state=CASE
                    WHEN EXISTS(SELECT 1 FROM effects e WHERE e.account=items.account AND e.job=items.job AND e.item=items.id AND e.attempt=items.attempt) THEN 'recheck'
                    WHEN control='pause' THEN 'paused'
                    WHEN control='cancel' THEN 'cancelled'
                    ELSE 'waiting' END,
                    revision=revision+1
                WHERE state='running';
                UPDATE items SET state='recheck',revision=revision+1 WHERE state='checking';"
            )?;
            Ok(())
        })?;
        Ok(Self {
            store,
            versions: Default::default(),
            guard,
            runtime: Arc::new(Mutex::new(Runtime::default())),
            stopping: Arc::new(AtomicBool::new(false)),
            wake: Default::default(),
        })
    }

    pub(crate) fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.suspend();
    }

    // 调度者退出后不再派发新任务。扫描可取消，已经派发的写入先等待回执。
    pub(crate) async fn drain(&self) -> Result<()> {
        let (scan, mut jobs, mut background) = {
            let mut runtime = self
                .runtime
                .lock()
                .map_err(|_| anyhow::anyhow!("任务队列不可用"))?;
            (
                runtime.scan.take(),
                std::mem::take(&mut runtime.jobs),
                std::mem::take(&mut runtime.background),
            )
        };
        if let Some(scan) = scan {
            scan.abort();
            let _ = scan.await;
        }
        let finished = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            for group in [&mut jobs, &mut background] {
                while let Some(result) = group.join_next().await {
                    result?;
                }
            }
            Ok::<_, anyhow::Error>(())
        })
        .await;
        if let Ok(result) = finished {
            return result;
        }
        // 保留未完成项及写入意图，重启时先查证，不能把超时视为写入失败。
        self.stop();
        jobs.shutdown().await;
        background.shutdown().await;
        anyhow::bail!("等待后台任务结束超时，重启后将核查中断任务")
    }

    pub(crate) fn suspend(&self) {
        if let Ok(mut runtime) = self.runtime.lock() {
            runtime.active_account = None;
            runtime.plans.clear();
            runtime.shares.clear();
        }
    }

    pub(crate) fn discard_session(&self, session: &str) {
        if let Ok(mut runtime) = self.runtime.lock() {
            runtime.plans.retain(|_, plan| plan.session != session);
        }
    }

    pub(crate) fn guard(&self) -> &Guard {
        &self.guard
    }

    pub(crate) fn accepting(&self, account: &str) -> bool {
        !self.stopping.load(Ordering::Acquire)
            && self
                .runtime
                .lock()
                .is_ok_and(|runtime| runtime.active_account.as_deref() == Some(account))
    }
}

pub(crate) fn insert_job(
    tx: &Transaction<'_>,
    account: &str,
    rule: Option<&str>,
    steps: &[Step],
) -> Result<String> {
    let job = Uuid::new_v4().to_string();
    let background = rule.is_none() && steps.first().is_some_and(|step| step.op.background());
    tx.execute("INSERT INTO jobs(account,id,rule,priority,created,background) VALUES (?1,?2,?3,(SELECT COALESCE(MAX(priority),0)+1 FROM jobs WHERE account=?1),?4,?5)", params![account, job, rule, now(),background])?;
    let ids: Vec<_> = steps.iter().map(|_| Uuid::new_v4().to_string()).collect();
    for (index, step) in steps.iter().enumerate() {
        let rounds = step.local_check.as_ref().map_or(0, |c| c.rounds);
        let retry_at = step.delay().map_or(0, |d| d.due(rounds));
        let initial = if step.delay().is_some() {
            "deferred"
        } else if rule.is_some() && step.relative.as_deref() == Some("") {
            "done"
        } else if step.decision == Decision::Skip && !step.verified {
            "skipped"
        } else {
            "waiting"
        };
        tx.execute("INSERT INTO items(account,job,id,ordinal,priority,parent,step,state,detail,checks,retry_at) VALUES (?1,?2,?3,?4,?4,?5,?6,?7,?8,?9,?10)",
            params![account, job, ids[index], index, step.parent.map(|parent| &ids[parent]), serde_json::to_string(step)?, initial, step.note,rounds,retry_at])?;
    }
    Ok(job)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod control_tests;

#[cfg(test)]
mod scan_tests;

#[cfg(test)]
mod recovery_tests;
