use std::path::Path;

use anyhow::Result;
use rusqlite::params;

use super::{Decision, Guard, Item, Operation, Queue, Step, insert_job, now, plan, scheduler};
use crate::protocol::{Action, Scope, Status, Write};

const ACCOUNT: &str = "虚构甲";

fn open(path: &Path) -> Result<Queue> {
    Queue::open(&path.join("queue.sqlite3"), Guard::new(vec![])?)
}

fn step(name: &str, parent: Option<usize>) -> Step {
    plan::basic(
        Operation::Upload,
        Item {
            name: name.into(),
            dir: name == "parent",
            ..Item::default()
        },
        format!("/{name}"),
        parent,
    )
}

fn seed(queue: &Queue, account: &str, steps: &[Step]) -> Result<String> {
    queue.store.write(|tx| insert_job(tx, account, None, steps))
}

fn control(
    queue: &Queue,
    request: &str,
    scope: Scope,
    action: Action,
) -> Result<super::WriteReceipt> {
    let state = queue.state_for_test(ACCOUNT)?;
    let revision = match &scope {
        Scope::Task(id) => {
            state
                .tasks
                .iter()
                .find(|task| task.id == *id)
                .unwrap()
                .revision
        }
        _ => state.revision,
    };
    queue.write(
        ACCOUNT,
        "会话",
        request,
        Write::Control {
            scope,
            action,
            revision,
        },
    )
}

fn set_phase(queue: &Queue, job: &str, ordinal: usize, phase: &str, control: &str) -> Result<()> {
    queue.store.write(|tx| {
        tx.execute(
            "UPDATE items SET state=?4, control=?5 WHERE account=?1 AND job=?2 AND ordinal=?3",
            params![ACCOUNT, job, ordinal, phase, control],
        )?;
        Ok(())
    })
}

fn item_phases(queue: &Queue, job: &str) -> Result<Vec<(String, String)>> {
    queue.store.read(|conn| {
        let mut rows = conn.prepare(
            "SELECT state,control FROM items WHERE account=?1 AND job=?2 ORDER BY ordinal",
        )?;
        let phases = rows.query_map(params![ACCOUNT, job], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(phases.collect::<rusqlite::Result<_>>()?)
    })
}

fn retain(queue: &Queue) -> Result<()> {
    queue.store.write(|tx| scheduler::sweep(tx, ACCOUNT))
}

#[test]
fn control_orders_waiting_tasks_and_keeps_cancellation_sticky() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let queue = open(directory.path())?;
    let job = seed(&queue, ACCOUNT, &[step("a", None), step("b", None)])?;
    let other = seed(&queue, "虚构乙", &[step("c", None)])?;
    assert_ne!(job, other);
    let original = queue.state_for_test(ACCOUNT)?;
    let a = Scope::Task(original.tasks[0].id.clone());
    let b = Scope::Task(original.tasks[1].id.clone());
    control(&queue, "移动", b.clone(), Action::Up)?;
    assert_eq!(queue.state_for_test(ACCOUNT)?.tasks[0].name, "b");
    let pause = Write::Control {
        scope: a.clone(),
        action: Action::Pause,
        revision: queue.state_for_test(ACCOUNT)?.tasks[1].revision,
    };
    let receipt = queue.write(ACCOUNT, "会话", "暂停", pause.clone())?;
    assert_eq!(queue.write(ACCOUNT, "会话", "暂停", pause)?, receipt);
    assert_eq!(
        queue.state_for_test(ACCOUNT)?.tasks[1].status,
        Status::Paused
    );
    assert!(control(&queue, "禁止移动", a.clone(), Action::Up).is_err());
    control(&queue, "恢复", a.clone(), Action::Resume)?;
    assert_eq!(
        queue.state_for_test(ACCOUNT)?.tasks[1].status,
        Status::Waiting
    );

    set_phase(&queue, &job, 0, "running", "run")?;
    control(&queue, "取消", a.clone(), Action::Cancel)?;
    control(&queue, "晚到的暂停", a.clone(), Action::Pause)?;
    control(&queue, "晚到的恢复", a, Action::Resume)?;
    control(&queue, "取消等待项", b, Action::Cancel)?;
    assert_eq!(
        item_phases(&queue, &job)?,
        [
            ("running".into(), "cancel".into()),
            ("cancelled".into(), "cancel".into())
        ]
    );
    assert_eq!(
        queue.state_for_test("虚构乙")?.tasks[0].status,
        Status::Waiting
    );
    Ok(())
}

#[test]
fn retry_requeues_failed_items_and_waits_for_their_dependencies() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let queue = open(directory.path())?;
    let job = seed(
        &queue,
        ACCOUNT,
        &[
            step("parent", None),
            step("child", Some(0)),
            step("grandchild", Some(1)),
            step("complete", None),
            step("unknown", None),
        ],
    )?;
    set_phase(&queue, &job, 0, "failed", "run")?;
    set_phase(&queue, &job, 3, "done", "run")?;
    set_phase(&queue, &job, 4, "unknown", "run")?;
    retain(&queue)?;
    assert_eq!(item_phases(&queue, &job)?[1].0, "blocked");
    assert_eq!(item_phases(&queue, &job)?[2].0, "blocked");
    let state = queue.state_for_test(ACCOUNT)?;
    let blocked: Vec<_> = state.tasks.iter().filter(|t| t.evidence.blocked).collect();
    assert_eq!(blocked.len(), 2);
    for task in blocked {
        assert_eq!(task.evidence.failed_parent.as_ref().unwrap().name, "parent");
    }
    control(&queue, "重试失败", Scope::Job(job.clone()), Action::Retry)?;
    assert_eq!(
        item_phases(&queue, &job)?
            .into_iter()
            .map(|entry| entry.0)
            .collect::<Vec<_>>(),
        ["waiting", "blocked", "blocked", "done", "unknown"]
    );

    set_phase(&queue, &job, 0, "done", "run")?;
    retain(&queue)?;
    assert_eq!(item_phases(&queue, &job)?[1].0, "waiting");
    assert_eq!(item_phases(&queue, &job)?[2].0, "blocked");
    set_phase(&queue, &job, 1, "done", "run")?;
    retain(&queue)?;
    assert_eq!(item_phases(&queue, &job)?[2].0, "waiting");
    Ok(())
}

#[test]
fn reboot_checks_durable_intents_before_honoring_cancellation() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let queue = open(directory.path())?;
    let job = seed(
        &queue,
        ACCOUNT,
        &[
            step("intent", None),
            step("paused", None),
            step("safe", None),
            step("cancel", None),
        ],
    )?;
    set_phase(&queue, &job, 0, "running", "cancel")?;
    set_phase(&queue, &job, 1, "running", "pause")?;
    set_phase(&queue, &job, 2, "running", "run")?;
    set_phase(&queue, &job, 3, "running", "cancel")?;
    queue.store.write(|tx| {
        tx.execute("INSERT INTO effects(account,job,item,attempt,sequence,intent)
            SELECT account,job,id,attempt,1,?3 FROM items WHERE account=?1 AND job=?2 AND ordinal=0",
            params![ACCOUNT,job,super::journal::encode(&super::journal::Step::Mkdir { parent: "/".into(), name: "intent".into() })?])?;
        Ok(())
    })?;
    drop(queue);
    let restored = open(directory.path())?;
    assert_eq!(
        item_phases(&restored, &job)?
            .into_iter()
            .map(|entry| entry.0)
            .collect::<Vec<_>>(),
        ["recheck", "paused", "waiting", "cancelled"]
    );
    Ok(())
}

#[test]
fn history_cleanup_preserves_recent_unresolved_baselines_and_request_receipts() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let queue = open(directory.path())?;
    let file = directory.path().join("user-file.txt");
    std::fs::write(&file, b"keep")?;
    let mut published = step("published", None);
    published.target = file.to_string_lossy().into_owned();
    let old = seed(&queue, ACCOUNT, &[published.clone()])?;
    let recent = seed(&queue, ACCOUNT, &[published])?;
    let unknown = seed(&queue, ACCOUNT, &[step("unknown", None)])?;
    let paused = seed(&queue, ACCOUNT, &[step("paused", None)])?;
    let skipped = seed(
        &queue,
        ACCOUNT,
        &[Step {
            decision: Decision::Skip,
            ..step("skipped", None)
        }],
    )?;
    set_phase(&queue, &old, 0, "done", "run")?;
    set_phase(&queue, &recent, 0, "done", "run")?;
    set_phase(&queue, &unknown, 0, "unknown", "run")?;
    set_phase(&queue, &paused, 0, "paused", "pause")?;
    let unknown_item = queue
        .state_for_test(ACCOUNT)?
        .tasks
        .iter()
        .find(|task| task.job == unknown)
        .unwrap()
        .id
        .clone();
    queue.store.write(|tx| {
        tx.execute("INSERT INTO rules(account,id,version,definition,next_run) VALUES(?1,'rule',1,'{}',0)", [ACCOUNT])?;
        tx.execute("INSERT INTO baselines(account,rule,version,path,source,destination,confirmed) VALUES(?1,'rule',1,'file','old','destination',0)", [ACCOUNT])?;
        tx.execute("INSERT INTO effects(account,job,item,attempt,sequence,intent) VALUES (?1,?2,?3,0,1,'{}')",
            params![ACCOUNT,unknown,unknown_item])?;
        tx.execute("INSERT INTO requests(account,id,fingerprint,job) VALUES(?1,'prior','receipt',?2)", params![ACCOUNT,old])?;
        tx.execute("UPDATE jobs SET finished=?2 WHERE account=?1 AND id IN (?3,?4,?5)",
            params![ACCOUNT,now()-31*24*60*60,old,unknown,paused])?;
        tx.execute("UPDATE jobs SET finished=?2 WHERE account=?1 AND id=?3",params![ACCOUNT,now()-29*24*60*60,recent])?;
        Ok(())
    })?;
    queue.store.write(|tx| {
        // 历史数据可使用旧时间戳，只有真正结束的批次才可清理。
        scheduler::sweep(tx, ACCOUNT)?;
        Ok(())
    })?;
    assert!(item_phases(&queue, &old)?.is_empty());
    assert_eq!(item_phases(&queue, &recent)?[0].0, "done");
    assert_eq!(item_phases(&queue, &paused)?[0].0, "paused");
    assert_eq!(item_phases(&queue, &unknown)?[0].0, "unknown");
    assert!(
        matches!(queue.lookup(ACCOUNT, "prior")?, super::WriteReceipt::Message(text) if text.contains("历史已清除"))
    );

    queue.store.write(|tx| {
        super::control::control(tx, ACCOUNT, &Scope::All, Action::Clear, 0)?;
        super::control::control(tx, ACCOUNT, &Scope::Task(unknown_item), Action::Forget, 0)?;
        let old_baseline: String = tx.query_row(
            "SELECT source FROM baselines WHERE account=?1",
            [ACCOUNT],
            |row| row.get(0),
        )?;
        assert_eq!(old_baseline, "old");
        let effects: u64 = tx.query_row(
            "SELECT COUNT(*) FROM effects WHERE account=?1",
            [ACCOUNT],
            |row| row.get(0),
        )?;
        assert_eq!(effects, 1);
        let visible: Vec<String> = tx
            .prepare("SELECT job FROM items WHERE account=?1 AND tracking=1 ORDER BY state")?
            .query_map([ACCOUNT], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(visible, [paused, skipped]);
        Ok(())
    })?;
    assert_eq!(std::fs::read(file)?, b"keep");
    Ok(())
}

#[test]
fn pausing_a_batch_keeps_an_individually_retried_item_undispatchable() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let queue = open(directory.path())?;
    let job = seed(&queue, ACCOUNT, &[step("failed", None)])?;
    set_phase(&queue, &job, 0, "failed", "run")?;
    control(&queue, "暂停批次", Scope::Job(job.clone()), Action::Pause)?;
    let task = queue.state_for_test(ACCOUNT)?.tasks[0].id.clone();
    control(
        &queue,
        "暂停中重试",
        Scope::Task(task.clone()),
        Action::Retry,
    )?;
    assert!(
        queue
            .store
            .read(|conn| scheduler::works_for_test(conn, ACCOUNT))?
            .is_empty()
    );
    control(&queue, "恢复批次", Scope::Job(job), Action::Resume)?;
    let ready = queue
        .store
        .read(|conn| scheduler::works_for_test(conn, ACCOUNT))?;
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].id, task);
    Ok(())
}

#[test]
fn forgotten_work_requires_explicit_release_and_never_replays_children() -> Result<()> {
    use crate::protocol::{Filter, TaskQuery};
    let temp = tempfile::tempdir()?;
    let queue = open(temp.path())?;
    let job = seed(
        &queue,
        ACCOUNT,
        &[step("parent", None), step("child", Some(0))],
    )?;
    set_phase(&queue, &job, 0, "unknown", "run")?;
    let task = queue
        .state_for_test(ACCOUNT)?
        .tasks
        .into_iter()
        .find(|task| task.status == Status::Unknown)
        .unwrap();
    let scope = Scope::Task(task.id.clone());
    assert!(control(&queue, "拒绝", scope.clone(), Action::Release).is_err());
    control(&queue, "隐藏", scope.clone(), Action::Forget)?;
    let hidden = TaskQuery {
        filter: Filter::Hidden,
        ..Default::default()
    };
    let list = queue.page_for_test(ACCOUNT, &hidden)?;
    assert!(list.tasks[0].evidence.hidden);
    assert!(queue.page_for_test("其他账号", &hidden)?.tasks.is_empty());
    assert_eq!(
        queue
            .store
            .read(|db| scheduler::works_for_test(db, ACCOUNT))?[0]
            .state,
        "unknown"
    );
    queue.write(
        ACCOUNT,
        "会话",
        "解除",
        Write::Control {
            scope,
            action: Action::Release,
            revision: list.tasks[0].revision,
        },
    )?;
    assert!(queue.page_for_test(ACCOUNT, &hidden)?.tasks.is_empty());
    assert!(
        queue
            .store
            .read(|db| scheduler::works_for_test(db, ACCOUNT))?
            .is_empty()
    );
    let phases = item_phases(&queue, &job)?;
    assert_eq!(phases[0].0, "released");
    assert_eq!(phases[1].0, "cancelled");
    Ok(())
}

#[test]
fn refresh_paths_are_account_scoped_and_never_expose_upload_sources() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let queue = open(dir.path())?;
    let mut file = step("cloud", None);
    file.source.path = "local-private".into();
    let job = seed(&queue, ACCOUNT, &[file])?;
    set_phase(&queue, &job, 0, "done", "run")?;
    let state = queue.state_for_test(ACCOUNT)?;
    assert_eq!(state.totals.changed_paths, ["/cloud"]);
    assert!(
        queue
            .state_for_test("其他账号")?
            .totals
            .changed_paths
            .is_empty()
    );
    let mut moved = step("new", None);
    moved.op = Operation::Move;
    moved.source.path = "/old".into();
    let job = seed(&queue, ACCOUNT, &[moved])?;
    set_phase(&queue, &job, 0, "done", "run")?;
    let state = queue.state_for_test(ACCOUNT)?;
    assert_eq!(state.totals.changed_paths, ["/old", "/new"]);
    assert_eq!(state.totals.files_changed, 2);
    Ok(())
}

#[test]
fn transfer_filters_apply_across_pages_without_touching_other_sources() -> Result<()> {
    use crate::protocol::{Filter, TASK_PAGE, TaskQuery};
    let directory = tempfile::tempdir()?;
    let queue = open(directory.path())?;
    let upload = step("手动上传", None);
    let mut download = step("手动下载", None);
    download.op = Operation::Download;
    let uploads = seed(&queue, ACCOUNT, &[upload.clone(), upload.clone()])?;
    let downloads = seed(&queue, ACCOUNT, &vec![download.clone(); TASK_PAGE + 2])?;
    let sync = queue
        .store
        .write(|tx| insert_job(tx, ACCOUNT, Some("规则"), &[upload, download]))?;
    for job in [&uploads, &downloads, &sync] {
        set_phase(&queue, job, 0, "done", "run")?;
    }
    let view = |filter| {
        queue.page_for_test(
            ACCOUNT,
            &TaskQuery {
                filter,
                ..Default::default()
            },
        )
    };
    let manual = view(Filter::Manual)?;
    assert!(manual.totals.more && manual.tasks.iter().all(|task| task.rule.is_none()));
    assert_eq!(view(Filter::Sync)?.tasks.len(), 2);
    assert_eq!(view(Filter::Upload)?.tasks.len(), 2);

    control(
        &queue,
        "暂停下载",
        Scope::Filtered(Filter::Download),
        Action::Pause,
    )?;
    let paused = view(Filter::Download)?;
    assert!(paused.totals.has_paused && paused.totals.has_done && !paused.totals.has_active);
    assert_eq!(paused.totals.waiting, 2);
    assert_eq!(paused.totals.paused, TASK_PAGE + 1);
    assert!(
        item_phases(&queue, &downloads)?[1..]
            .iter()
            .all(|(s, _)| s == "paused")
    );
    for job in [&uploads, &sync] {
        assert_eq!(item_phases(&queue, job)?[1].0, "waiting");
    }
    control(
        &queue,
        "继续下载",
        Scope::Filtered(Filter::Download),
        Action::Resume,
    )?;
    assert!(view(Filter::Download)?.totals.has_active);
    control(
        &queue,
        "取消手动",
        Scope::Filtered(Filter::Manual),
        Action::Cancel,
    )?;
    assert_eq!(
        item_phases(&queue, &downloads)?[TASK_PAGE + 1].0,
        "cancelled"
    );
    assert_eq!(item_phases(&queue, &uploads)?[1].0, "cancelled");
    assert_eq!(item_phases(&queue, &sync)?[1].0, "waiting");
    control(
        &queue,
        "清除同步",
        Scope::Filtered(Filter::Sync),
        Action::Clear,
    )?;
    assert!(!view(Filter::Sync)?.totals.has_done);
    assert!(view(Filter::Manual)?.totals.has_done);
    assert!(
        control(
            &queue,
            "无效筛选",
            Scope::Filtered(Filter::Done),
            Action::Cancel
        )
        .is_err()
    );
    Ok(())
}
