use super::tests::{fake_cloud, fixture};
use crate::protocol::{Decision, Draft, Operation, RuleSpec, Write};
use anyhow::Result;
use httpmock::prelude::*;
use serde_json::json;
use sha2::{Digest, Sha256};

#[tokio::test]
async fn sync_scans_once_per_page_and_revalidates_before_baseline() -> Result<()> {
    for upload in [true, false] {
        let (temp, queue) = fixture();
        let local = temp.path().join("local");
        std::fs::create_dir(&local)?;
        let server = MockServer::start();
        let cloud = fake_cloud(&server);
        let mut files = Vec::new();
        for i in 0..4 {
            let name = format!("{i}.txt");
            std::fs::write(local.join(&name), b"aaaa")?;
            files.push(json!({"fileId":format!("file-{i}"),"name":name,"type":"file","size":4,
                "contentHashAlgorithm":"SHA256","contentHash":hex::encode(Sha256::digest(b"aaaa"))}));
        }
        let dir = |parent: &str, items: serde_json::Value| {
            server.mock(|when, then| {
                when.method(POST)
                    .path("/file/list")
                    .json_body_includes(json!({"parentFileId":parent}).to_string());
                then.json_body(json!({"success":true,"data":{"items":items}}));
            })
        };
        let root = dir("/", json!([{"fileId":"a-id","type":"folder","name":"a"}]));
        let a = dir(
            "a-id",
            json!([{"fileId":"b-id","type":"folder","name":"b"}]),
        );
        let mut b = dir("b-id", json!(files));
        let spec = RuleSpec {
            name: "同步".into(),
            local: local.display().to_string(),
            cloud: "/a/b".into(),
            upload,
            interval_minutes: 15,
            stable_for: 0,
            excludes: vec![],
        };
        let plan = queue
            .prepare(
                "甲",
                "会话",
                cloud.clone(),
                Draft {
                    op: Operation::Sync(spec),
                    sources: vec![],
                    target: String::new(),
                },
            )
            .await?;
        assert_eq!(plan.rows.len(), 4);
        assert!(plan.rows.iter().all(|r| r.note == "两端 SHA-256 一致"));
        root.assert_calls(1);
        a.assert_calls(1);
        b.assert_calls(1);
        // 预览后改变其中一项，不能用旧快照为它写入基线。
        b.delete();
        files[0]["contentHash"] = json!(hex::encode(Sha256::digest(b"bbbb")));
        let changed = dir("b-id", json!(files));
        queue.write(
            "甲",
            "会话",
            "保存",
            Write::Commit {
                plan: plan.id,
                decisions: vec![Decision::Skip; 4],
            },
        )?;
        queue.tick("甲", cloud).await?;
        queue.drain().await?;
        let paths = queue.store.read(|conn| {
            let mut query = conn.prepare("SELECT path FROM baselines ORDER BY path")?;
            Ok(query
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })?;
        assert_eq!(paths, ["1.txt", "2.txt", "3.txt"]);
        root.assert_calls(9);
        a.assert_calls(9);
        changed.assert_calls(4);
    }
    Ok(())
}

#[tokio::test]
async fn sync_nested_directories_use_ids_and_require_complete_pages() -> Result<()> {
    let (temp, queue) = fixture();
    let local = temp.path().join("local");
    std::fs::create_dir_all(local.join("nested"))?;
    std::fs::write(local.join("nested/item"), b"aaaa")?;
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let page = |parent: &str, cursor: &str, items: serde_json::Value, next: &str| {
        server.mock(|when, then| {
            when.method(POST).path("/file/list").json_body_includes(
                json!({"parentFileId":parent,"pageInfo":{"pageCursor":cursor}}).to_string(),
            );
            then.json_body(json!({"success":true,"data":{"items":items,"nextPageCursor":next}}));
        })
    };
    let root = page(
        "/",
        "",
        json!([{"fileId":"dir","name":"nested","type":"folder"}]),
        "",
    );
    let first = page("dir", "", json!([]), "more");
    let mut last = page(
        "dir",
        "more",
        json!([{"fileId":"file","name":"item","type":"file","size":4,
        "contentHashAlgorithm":"SHA256","contentHash":hex::encode(Sha256::digest(b"aaaa"))}]),
        "",
    );
    let spec = |upload| RuleSpec {
        name: "同步".into(),
        local: local.display().to_string(),
        cloud: "/".into(),
        upload,
        interval_minutes: 15,
        stable_for: 0,
        excludes: vec![],
    };
    for upload in [true, false] {
        let rows = crate::sync::prepare(&queue, cloud.personal(), &spec(upload)).await?;
        assert_eq!(rows.len(), 2);
        assert!(rows[1].1.verified);
    }
    root.assert_calls(2);
    first.assert_calls(2);
    last.assert_calls(2);
    last.delete();
    let cycle = page(
        "dir",
        "more",
        json!([{"fileId":"dir","name":"cycle","type":"folder"}]),
        "",
    );
    for upload in [true, false] {
        assert!(
            crate::sync::prepare(&queue, cloud.personal(), &spec(upload))
                .await
                .is_err()
        );
    }
    cycle.assert_calls(2);
    Ok(())
}

#[tokio::test]
async fn empty_scan_updates_success_and_records_missing_root_without_creating_more_jobs()
-> Result<()> {
    let (temp, queue) = fixture();
    let root = temp.path().join("empty");
    std::fs::create_dir(&root)?;
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let _list = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    let spec = RuleSpec {
        name: "空目录".into(),
        local: root.display().to_string(),
        cloud: "/".into(),
        upload: true,
        interval_minutes: 15,
        stable_for: 0,
        excludes: vec![],
    };
    let plan = queue
        .prepare(
            "a",
            "s",
            cloud.clone(),
            Draft {
                op: Operation::Sync(spec),
                sources: vec![],
                target: String::new(),
            },
        )
        .await?;
    queue.write(
        "a",
        "s",
        "id",
        Write::Commit {
            plan: plan.id,
            decisions: vec![Decision::Skip],
        },
    )?;
    queue.tick("a", cloud.clone()).await?;
    queue.drain().await?;
    let run = || {
        queue.store.write(|tx| {
            tx.execute("UPDATE rules SET next_run=0", [])?;
            Ok(())
        })
    };
    run()?;
    crate::sync::tick(&queue, "a", cloud.clone()).await?;
    let state = queue.state_for_test("a")?;
    let success = state.rules[0].last_success;
    assert!(success.is_some());
    assert_eq!(state.tasks.len(), 1);
    std::fs::rename(&root, temp.path().join("unmounted"))?;
    run()?;
    crate::sync::tick(&queue, "a", cloud).await?;
    let rule = queue.state_for_test("a")?.rules.remove(0);
    assert!(rule.last_error.unwrap().contains("挂载"));
    assert_eq!(rule.last_success, success);
    assert!(rule.next_run > rule.last_attempt.unwrap());
    Ok(())
}

#[tokio::test]
async fn sync_never_merges_a_directory_into_an_existing_file() -> Result<()> {
    let (temp, queue) = fixture();
    let root = temp.path().join("local");
    std::fs::create_dir_all(root.join("nested"))?;
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let _list=server.mock(|when,then|{
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[{"fileId":"id","type":"file","name":"nested","size":4}]}}));
    });
    let spec = RuleSpec {
        name: "同名异类".into(),
        local: root.display().to_string(),
        cloud: "/".into(),
        upload: true,
        interval_minutes: 15,
        stable_for: 0,
        excludes: vec![],
    };
    let plan = queue
        .prepare(
            "a",
            "s",
            cloud,
            Draft {
                op: Operation::Sync(spec),
                sources: vec![],
                target: String::new(),
            },
        )
        .await?;
    assert_eq!(plan.rows.len(), 1);
    assert_eq!(plan.rows[0].decision, Decision::Skip);
    assert_eq!(plan.rows[0].choices, vec![Decision::Skip]);
    assert!(plan.metrics[0].conflict);
    Ok(())
}

#[tokio::test]
async fn sync_upload_only_checks_directories_with_local_candidates() -> Result<()> {
    let (temp, queue) = fixture();
    let local = temp.path().join("local");
    std::fs::create_dir_all(&local)?;
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let root = server.mock(|w, t| {
        w.path("/file/list")
            .json_body_includes(json!({"parentFileId":"/"}).to_string());
        t.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"unrelated","type":"folder","name":"archive"},
            {"fileId":"excluded","type":"folder","name":"ignored"}
        ]}}));
    });
    let other = server.mock(|w, t| {
        w.any_request();
        t.status(500);
    });
    let spec = RuleSpec {
        name: "只查来源".into(),
        local: local.display().to_string(),
        cloud: "/".into(),
        upload: true,
        interval_minutes: 15,
        stable_for: 0,
        excludes: vec!["ignored".into()],
    };
    std::fs::create_dir(local.join("ignored"))?;
    crate::sync::prepare(&queue, cloud.personal(), &spec).await?;
    root.assert_calls(0);
    std::fs::write(local.join("a"), b"a")?;
    std::fs::write(local.join("b"), b"b")?;
    let rows = crate::sync::prepare(&queue, cloud.personal(), &spec).await?;
    assert_eq!(rows.len(), 2);
    root.assert_calls(1);
    other.assert_calls(0);
    Ok(())
}

#[tokio::test]
async fn sync_stability_preview_and_recheck_survive_restart() -> Result<()> {
    use crate::protocol::{Action, Filter, PlanKind, Scope, Status, TaskQuery};
    use crate::store::now;
    for upload in [true, false] {
        let (tmp, queue) = fixture();
        let local = tmp.path().join("root");
        std::fs::create_dir(&local)?;
        let path = local.join("file");
        std::fs::write(&path, b"same")?;
        let server = MockServer::start();
        let cloud = fake_cloud(&server);
        let listing=server.mock(|w,t|{
            w.path("/file/list");
            t.json_body(json!({"success":true,"data":{"items":[{
                "fileId":"id","name":"file","type":"file","size":4,"contentHashAlgorithm":"SHA256","contentHash":hex::encode(Sha256::digest(b"same"))
            }]}}));
        });
        let draft = Draft {
            op: Operation::Sync(RuleSpec {
                name: "稳定".into(),
                local: local.display().to_string(),
                cloud: "/".into(),
                upload,
                interval_minutes: 15,
                stable_for: 111,
                excludes: vec![],
            }),
            sources: vec![],
            target: String::new(),
        };
        let plan = queue.prepare("甲", "会话", cloud.clone(), draft).await?;
        assert_eq!(plan.metrics[0].kind, PlanKind::Deferred);
        assert!(!plan.metrics[0].conflict);
        queue.write(
            "甲",
            "会话",
            "创建",
            Write::Commit {
                plan: plan.id,
                decisions: vec![Decision::Skip],
            },
        )?;
        drop(queue);
        let queue = super::Queue::open(
            &tmp.path().join("queue.sqlite3"),
            crate::paths::Guard::new(vec![])?,
        )?;
        queue.runtime.lock().unwrap().active_account = Some("甲".into());
        let state = queue.state_for_test("甲")?;
        let rule = &state.rules[0];
        assert_eq!(rule.spec.stable_for, 111);
        assert_eq!(rule.delayed, [0, 1, 0]);
        assert_eq!(rule.issues, 0);
        assert_eq!(rule.stable_at, Some(rule.next_run));
        assert!((now() + 90..=now() + 112).contains(&rule.next_run));
        assert_eq!(state.tasks[0].status, Status::Deferred);
        assert_eq!(state.totals.waiting + state.totals.running, 0);
        let command = |action, key| -> Result<()> {
            let rule = queue.state_for_test("甲")?.rules.remove(0);
            queue.write(
                "甲",
                "会话",
                key,
                Write::Control {
                    scope: Scope::Rule(rule.id),
                    action,
                    revision: rule.revision,
                },
            )?;
            Ok(())
        };
        command(Action::Pause, "暂停")?;
        let before = listing.calls();
        crate::sync::tick(&queue, "甲", cloud.clone()).await?;
        listing.assert_calls(before);
        for (action, key) in [(Action::Resume, "恢复"), (Action::RunNow, "立即")] {
            command(action, key)?;
            crate::sync::tick(&queue, "甲", cloud.clone()).await?;
        }
        let issues = queue.page_for_test(
            "甲",
            &TaskQuery {
                rule: Some(rule.id.clone()),
                filter: Filter::Unknown,
                ..Default::default()
            },
        )?;
        assert_eq!(issues.rules[0].issues, 1);
        assert_eq!(issues.tasks.len(), 1);
        assert_eq!(issues.tasks[0].status, Status::Deferred);
        assert!(issues.rules[0].last_success.is_none());
        let baselines = || {
            queue.store.read(|c| {
                Ok(c.query_row("SELECT count(*) FROM baselines", [], |r| {
                    r.get::<_, usize>(0)
                })?)
            })
        };
        assert_eq!(baselines()?, 0);
        let f = std::fs::File::options().write(true).open(&path)?;
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(200))?;
        drop(f);
        queue.store.write(|tx| {
            tx.execute("UPDATE rules SET next_run=0", [])?;
            Ok(())
        })?;
        crate::sync::tick(&queue, "甲", cloud.clone()).await?;
        let ready = queue.state_for_test("甲")?;
        assert_eq!(ready.rules[0].delayed, [0; 3]);
        assert_eq!(ready.rules[0].issues, 0);
        assert_eq!(ready.totals.waiting, 1);
        // 在扫描与执行之间同大小改写，原计划不得推进基线。
        std::fs::write(&path, b"edit")?;
        queue.tick("甲", cloud.clone()).await?;
        queue.drain().await?;
        assert_eq!(baselines()?, 0);
        assert_eq!(
            queue.state_for_test("甲")?.tasks[0].status,
            Status::Deferred
        );
        command(Action::Delete, "删除")?;
        assert!(queue.state_for_test("甲")?.tasks.is_empty());
        assert_eq!(std::fs::read(path)?, b"edit");
    }
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn sync_busy_file_backoff_does_not_hold_ready_peer() -> Result<()> {
    let (tmp, queue) = fixture();
    let root = tmp.path().join("root");
    std::fs::create_dir(&root)?;
    let path = root.join("busy");
    std::fs::write(&path, b"busy")?;
    std::fs::write(root.join("ready"), b"ready")?;
    let lock = std::fs::File::open(&path)?;
    fs2::FileExt::try_lock_exclusive(&lock)?;
    let server = MockServer::start();
    server.mock(|w, t| {
        w.path("/file/list");
        t.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    let cloud = fake_cloud(&server);
    let draft = Draft {
        op: Operation::Sync(RuleSpec {
            name: "锁".into(),
            local: root.display().to_string(),
            cloud: "/".into(),
            upload: true,
            interval_minutes: 15,
            stable_for: 0,
            excludes: vec![],
        }),
        sources: vec![],
        target: String::new(),
    };
    let plan = queue.prepare("甲", "会话", cloud.clone(), draft).await?;
    let decisions = plan.rows.iter().map(|r| r.decision.clone()).collect();
    queue.write(
        "甲",
        "会话",
        "保存",
        Write::Commit {
            plan: plan.id,
            decisions,
        },
    )?;
    let state = queue.state_for_test("甲")?;
    assert_eq!(state.rules[0].delayed, [1, 0, 0]);
    assert_eq!(state.totals.waiting, 1);
    queue.runtime.lock().unwrap().active_account = Some("甲".into());
    std::fs::remove_file(root.join("ready"))?;
    for seconds in [60, 120, 300, 900] {
        let rule = queue.state_for_test("甲")?.rules.remove(0);
        assert!((seconds - 3..=seconds).contains(&(rule.next_run - crate::store::now())));
        queue.store.write(|tx| {
            tx.execute("UPDATE items SET state='done' WHERE state='waiting'", [])?;
            tx.execute("UPDATE rules SET next_run=0", [])?;
            Ok(())
        })?;
        crate::sync::tick(&queue, "甲", cloud.clone()).await?;
    }
    drop(lock);
    queue.store.write(|tx| {
        tx.execute("UPDATE rules SET next_run=0", [])?;
        Ok(())
    })?;
    crate::sync::tick(&queue, "甲", cloud.clone()).await?;
    assert_eq!(queue.state_for_test("甲")?.totals.waiting, 1);
    Ok(())
}

#[tokio::test]
async fn edit_rule_preserves_identity_pause_baselines_and_deferred_time() -> Result<()> {
    use crate::protocol::{Action, Scope};
    let (tmp, queue) = fixture();
    let local = tmp.path().join("source");
    std::fs::create_dir(&local)?;
    std::fs::write(local.join("file"), b"hello")?;
    let server = MockServer::start();
    server.mock(|w, t| {
        w.path("/file/list");
        t.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    let cloud = fake_cloud(&server);
    let mut spec = RuleSpec {
        name: "资料".into(),
        local: local.display().to_string(),
        cloud: "/".into(),
        upload: true,
        interval_minutes: 15,
        stable_for: 60,
        excludes: vec![],
    };
    let plan = queue
        .prepare(
            "甲",
            "会话",
            cloud.clone(),
            Draft {
                op: Operation::Sync(spec.clone()),
                sources: vec![],
                target: String::new(),
            },
        )
        .await?;
    queue.write(
        "甲",
        "会话",
        "创建",
        Write::Commit {
            plan: plan.id,
            decisions: vec![Decision::Skip],
        },
    )?;
    let current = || -> Result<_> {
        let mut state = queue.state_for_test("甲")?;
        assert_eq!(state.rules.len(), 1);
        Ok(state.rules.remove(0))
    };
    let original = current()?;
    queue.write(
        "甲",
        "会话",
        "暂停",
        Write::Control {
            scope: Scope::Rule(original.id.clone()),
            action: Action::Pause,
            revision: original.revision,
        },
    )?;
    queue.store.write(|tx|{
        tx.execute("INSERT INTO baselines(account,rule,version,path,source,destination,confirmed) VALUES('甲',?1,1,'old','hash','id',1)",[&original.id])?;
        Ok(())
    })?;
    let baselines = || {
        queue.store.read(|conn| {
            Ok(conn.query_row("SELECT count(*) FROM baselines", [], |r| r.get::<_, u32>(0))?)
        })
    };
    let rev = current()?.revision;
    let edit = |spec: &RuleSpec, revision, plan| Write::EditRule {
        id: original.id.clone(),
        revision,
        spec: Box::new(spec.clone()),
        plan,
    };
    spec.interval_minutes = 5;
    spec.stable_for = 120;
    assert!(
        queue
            .write("甲", "会话", "无预览", edit(&spec, rev, None))
            .is_err()
    );
    let preview = queue
        .prepare_rule_edit(
            "甲",
            "会话",
            cloud.clone(),
            original.id.clone(),
            spec.clone(),
        )
        .await?;
    let write = edit(&spec, rev, Some(preview.id.clone()));
    assert!(
        queue
            .write("甲", "另一个会话", "越界", write.clone())
            .is_err()
    );
    assert!(
        queue
            .write(
                "甲",
                "会话",
                "错误提交",
                Write::Commit {
                    plan: preview.id.clone(),
                    decisions: vec![Decision::Skip]
                }
            )
            .is_err()
    );
    let mut invalid = spec.clone();
    invalid.stable_for = 10;
    assert!(
        queue
            .write("甲", "会话", "错配", edit(&invalid, rev, Some(preview.id)))
            .is_err()
    );
    for _ in 0..2 {
        queue.write("甲", "会话", "保存", write.clone())?;
    }
    let saved = current()?;
    assert!(saved.paused);
    assert_eq!(saved.spec, spec);
    assert_eq!(saved.id, original.id);
    assert_eq!(saved.next_run, original.next_run + 60);
    assert_eq!(saved.stable_at, Some(saved.next_run));
    assert_eq!(baselines()?, 1);
    assert_eq!(queue.state_for_test("甲")?.tasks.len(), 1);
    spec.name = "新名称".into();
    spec.interval_minutes = 1;
    assert!(
        queue
            .write("甲", "会话", "过期", edit(&spec, rev, None))
            .is_err()
    );
    queue.write("甲", "会话", "仅周期", edit(&spec, saved.revision, None))?;
    let scheduled = current()?;
    assert!((58..=60).contains(&(scheduled.next_run - crate::store::now())));
    assert_eq!(scheduled.spec, spec);
    // 模拟上次执行在很久以前，随后单独调稳定期应保留刚设定的普通周期。
    queue.store.write(|tx| {
        tx.execute(
            "UPDATE rules SET last_attempt=last_attempt-600 WHERE id=?1",
            [&original.id],
        )?;
        Ok(())
    })?;
    spec.stable_for = 180;
    let preview = queue
        .prepare_rule_edit(
            "甲",
            "会话",
            cloud.clone(),
            original.id.clone(),
            spec.clone(),
        )
        .await?;
    queue.write(
        "甲",
        "会话",
        "仅稳定期",
        edit(&spec, scheduled.revision, Some(preview.id)),
    )?;
    let adjusted = current()?;
    assert_eq!(adjusted.next_run, scheduled.next_run);
    assert_eq!(adjusted.stable_at, Some(original.next_run + 120));
    let other = tmp.path().join("other");
    std::fs::create_dir(&other)?;
    spec.local = other.display().to_string();
    let preview = queue
        .prepare_rule_edit("甲", "会话", cloud, original.id.clone(), spec.clone())
        .await?;
    queue.write(
        "甲",
        "会话",
        "换根",
        edit(&spec, adjusted.revision, Some(preview.id)),
    )?;
    assert_eq!(baselines()?, 0);
    assert!(queue.state_for_test("甲")?.tasks.is_empty());
    assert_eq!(std::fs::read(local.join("file"))?, b"hello");
    drop(queue);
    let reopened = super::Queue::open(
        &tmp.path().join("queue.sqlite3"),
        crate::paths::Guard::new(vec![])?,
    )?;
    let rule = reopened.state_for_test("甲")?.rules.remove(0);
    assert!(rule.paused);
    assert_eq!(rule.spec, spec);
    assert_eq!(rule.id, original.id);
    Ok(())
}
