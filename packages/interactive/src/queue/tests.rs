mod execution;

use super::*;
use crate::protocol::{Action, Draft, Scope, Status, Write};
use anyhow::Context;
use cloud139::Cloud139;
use cloud139::Config;
use httpmock::prelude::*;
use rusqlite::OptionalExtension;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;

pub(super) fn fixture() -> (tempfile::TempDir, Queue) {
    let temporary = tempfile::tempdir().unwrap();
    let queue = Queue::open(
        &temporary.path().join("queue.sqlite3"),
        Guard::new(Vec::new()).unwrap(),
    )
    .unwrap();
    (temporary, queue)
}

pub(super) fn fake_cloud(mock: &MockServer) -> Cloud139 {
    let mut config = Config::default();
    config.personal_cloud_host = Some(mock.base_url());
    Cloud139::new(config).unwrap()
}

#[tokio::test]
async fn download_rechecks_protected_targets_inside_an_allowed_directory() -> Result<()> {
    let server = MockServer::start();
    let names = ["cloud139rc.toml", "service.log", "alias.png", "image.png"];
    let items: Vec<_> = names
        .iter()
        .map(|name| json!({"fileId":name,"name":name,"type":"file","size":8}))
        .collect();
    server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":items}}));
    });
    let link = server.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.status(500);
    });
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let config = root.join(names[0]);
    let log = root.join(names[1]);
    let state = root.join("state");
    std::fs::create_dir(&state)?;
    std::fs::write(&config, b"original")?;
    std::fs::hard_link(&config, root.join(names[2]))?;
    let guard = Guard::new(vec![config.clone(), log, state.clone()])?;
    let queue = Queue::open(&state.join("queue.sqlite3"), guard)?;
    let draft = |name: &str| Draft {
        op: Operation::Download,
        sources: vec![Item {
            path: format!("/{name}"),
            name: name.into(),
            id: name.into(),
            ..Item::default()
        }],
        target: root.to_string_lossy().into_owned(),
    };
    for name in &names[..3] {
        let error = queue
            .prepare("a", "s", fake_cloud(&server), draft(name))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("不能选择账号配置"));
    }
    let plan = queue
        .prepare("a", "s", fake_cloud(&server), draft(names[3]))
        .await?;
    queue.write(
        "a",
        "s",
        "download",
        Write::Commit {
            plan: plan.id,
            decisions: vec![Decision::Apply],
        },
    )?;
    // 提交后才出现的硬链接也必须在请求正文前被拒绝。
    std::fs::hard_link(&config, root.join(names[3]))?;
    queue.tick("a", fake_cloud(&server)).await?;
    queue.drain().await?;
    assert_eq!(queue.state_for_test("a")?.tasks[0].status, Status::Failed);
    link.assert_calls(0);
    assert_eq!(std::fs::read(config)?, b"original");
    Ok(())
}

#[tokio::test]
async fn direct_rename_rechecks_the_source_and_rejects_late_conflicts() -> Result<()> {
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"source","name":"原名","type":"file","size":8},
            {"fileId":"other","name":"已存在","type":"file","size":8}
        ]}}));
    });
    let update = server.mock(|when, then| {
        when.method(POST).path("/file/update");
        then.json_body(json!({"success":true}));
    });
    for (id, name) in [("旧标识", "新名"), ("source", "已存在")] {
        let (_temp, queue) = fixture();
        let source = Item {
            id: id.into(),
            name: "原名".into(),
            path: "/原名".into(),
            size: Some(8),
            ..Item::default()
        };
        for invalid in ["", ".", "..", "../跨目录", "原名"] {
            let write = Write::Rename {
                source: source.clone(),
                name: invalid.into(),
            };
            assert!(queue.write("a", "s", "invalid", write).is_err());
        }
        let write = Write::Rename {
            source,
            name: name.into(),
        };
        let receipt = queue.write("a", "s", "request", write.clone())?;
        assert_eq!(queue.write("a", "s", "request", write)?, receipt);
        assert_eq!(queue.state_for_test("a")?.totals.background[0].pending, 1);
        queue.tick("a", fake_cloud(&server)).await?;
        queue.drain().await?;
        let state = queue.state_for_test("a")?;
        assert!(state.tasks.is_empty());
        assert_eq!(state.totals.background[0].failed(), 1);
        assert_eq!(state.totals.files_changed, 0);
    }
    list.assert_calls(3);
    update.assert_calls(0);
    Ok(())
}

#[tokio::test]
async fn commit_is_idempotent_and_account_scoped_across_restart() {
    let (temporary, queue) = fixture();
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(POST).path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    let plan = queue
        .prepare(
            "甲",
            "会话",
            fake_cloud(&server),
            Draft {
                op: Operation::Mkdir,
                sources: vec![],
                target: "/待创建".into(),
            },
        )
        .await
        .unwrap();
    let write = Write::Commit {
        plan: plan.id,
        decisions: vec![Decision::Apply],
    };
    assert!(
        queue
            .write("乙", "会话", "失败请求", write.clone())
            .is_err()
    );
    assert!(
        queue
            .write("甲", "其他会话", "失败请求", write.clone())
            .is_err()
    );
    let original = queue
        .write("甲", "会话", "同一请求", write.clone())
        .unwrap();
    assert_eq!(
        queue
            .write("甲", "其他会话", "同一请求", write.clone())
            .unwrap(),
        original
    );
    assert!(
        queue
            .write(
                "甲",
                "会话",
                "同一请求",
                Write::SetLimit {
                    limit: 6,
                    revision: 1
                }
            )
            .is_err()
    );
    assert_eq!(
        queue.state_for_test("甲").unwrap().totals.background.len(),
        1
    );
    assert!(queue.state_for_test("乙").unwrap().tasks.is_empty());
    let limit = queue.state_for_test("甲").unwrap();
    assert_eq!(limit.limit, 5);
    queue
        .write(
            "甲",
            "会话",
            "设置",
            Write::SetLimit {
                limit: 16,
                revision: limit.revision,
            },
        )
        .unwrap();
    drop(queue);
    let restored = Queue::open(
        &temporary.path().join("queue.sqlite3"),
        Guard::new(vec![]).unwrap(),
    )
    .unwrap();
    assert_eq!(restored.state_for_test("乙").unwrap().limit, 16);
    assert_eq!(restored.lookup("甲", "同一请求").unwrap(), original);
    assert_eq!(
        restored.write("甲", "会话", "同一请求", write).unwrap(),
        original
    );
    assert!(restored.lookup("乙", "同一请求").is_err());
    list.assert_calls(1);
}

#[tokio::test]
async fn trash_dispatches_one_hundred_and_one_with_partial_result_evidence() {
    let (_temporary, queue) = fixture();
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let ids: Vec<_> = (0..101).map(|index| format!("file-{index}")).collect();
    let entries: Vec<_> = ids
        .iter()
        .map(|id| json!({"fileId":id,"type":"file","name":"同名","remainingTime":0}))
        .collect();
    let picked: Vec<_> = ids
        .iter()
        .map(|id| Item {
            id: id.clone(),
            ..Item::default()
        })
        .collect();
    let _list = server.mock(|when, then| {
        when.method(POST).path("/recyclebin/list");
        then.json_body(json!({"success":true,"data":{"items":entries}}));
    });
    let first = server.mock(|when, then| {
        when.method(POST)
            .path("/file/batchDelete")
            .json_body(json!({"fileIds":&ids[..100]}));
        then.json_body(json!({"success":true,"data":{"taskId":"first"}}));
    });
    let last = server.mock(|when, then| {
        when.method(POST)
            .path("/file/batchDelete")
            .json_body(json!({"fileIds":&ids[100..]}));
        then.json_body(json!({"success":true,"data":{"taskId":"last"}}));
    });
    let results: Vec<_> = ids[..99]
        .iter()
        .map(|id| json!({"fileId":id,"errCode":"0000"}))
        .chain(std::iter::once(
            json!({"fileId":ids[99],"errCode":"04000002","success":false}),
        ))
        .collect();
    let first_result = server.mock(|when, then| {
        when.method(POST).path("/task/get").json_body(json!({"taskId":"first"}));
        then.json_body(json!({"success":true,"data":{"taskInfo":{"taskId":"first","status":"PartialSucceed"},"batchFileResults":results}}));
    });
    let last_result = server.mock(|when, then| {
        when.method(POST).path("/task/get").json_body(json!({"taskId":"last"}));
        then.json_body(json!({"success":true,"data":{"taskInfo":{"taskId":"last","status":"Succeed"},"batchFileResults":[{"fileId":ids[100],"errCode":"0000"}]}}));
    });
    let plan = queue
        .prepare(
            "甲",
            "会话",
            cloud.clone(),
            Draft {
                op: Operation::Purge,
                sources: picked,
                target: String::new(),
            },
        )
        .await
        .unwrap();
    first.assert_calls(0);
    last.assert_calls(0);
    assert_eq!(plan.rows.len(), 101);
    assert!(plan.rows.iter().all(|row| row.choices == [Decision::Apply]));
    let receipt = queue
        .write(
            "甲",
            "会话",
            "删除",
            Write::Commit {
                plan: plan.id,
                decisions: vec![Decision::Apply; 101],
            },
        )
        .unwrap();
    assert_eq!(queue.lookup("甲", "删除").unwrap(), receipt);
    let WriteReceipt::Background(job) = receipt else {
        panic!("应返回永久删除批次")
    };
    let state = queue.state_for_test("甲").unwrap();
    assert!(state.tasks.is_empty());
    assert_eq!(state.totals.background[0].pending, 101);
    assert_eq!(state.totals.waiting, 0);
    assert_eq!(queue.background("甲", &job).unwrap().pending, 101);
    assert!(queue.background("乙", &job).is_err());
    // 传输名额全部占用，暂停全部传输也不能阻塞弹窗内的永久删除。
    queue
        .write(
            "甲",
            "会话",
            "暂停传输",
            Write::Control {
                scope: Scope::All,
                action: Action::Pause,
                revision: state.revision,
            },
        )
        .unwrap();
    let occupied = {
        let mut runtime = queue.runtime.lock().unwrap();
        (0..state.limit)
            .map(|_| runtime.jobs.spawn(std::future::pending()))
            .collect::<Vec<_>>()
    };
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            queue.tick("甲", cloud.clone()).await.unwrap();
            let progress = queue.background("甲", &job).unwrap();
            if progress.pending == 0 {
                assert_eq!(progress.total, 101);
                assert_eq!(progress.done, 100);
                let progress = queue
                    .page("甲", &Default::default(), Some(&(job.clone(), 0)))
                    .unwrap()
                    .totals
                    .background
                    .remove(0);
                assert_eq!(progress.issues.len(), 1);
                assert!(
                    progress.issues[0].contains("100. 同名 · 失败"),
                    "{progress:?}"
                );
                let state = queue.state_for_test("甲").unwrap();
                assert!(state.tasks.is_empty());
                assert!(!state.totals.has_done);
                assert_eq!(state.totals.background[0].pending, 0);
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    for handle in occupied {
        handle.abort();
    }
    first.assert_calls(1);
    last.assert_calls(1);
    first_result.assert_calls(1);
    last_result.assert_calls(1);
}

#[tokio::test]
async fn recovery_never_reissues_interrupted_write() {
    use super::journal::{Receipt, Step as Effect};
    let (temporary, queue) = fixture();
    let mut step = plan::basic(
        Operation::Purge,
        Item {
            id: "old".into(),
            name: "old".into(),
            ..Item::default()
        },
        String::new(),
        None,
    );
    step.note = Some("永久删除".into());
    let job = queue.store.write(|tx| {
        let job = insert_job(tx, "旧", None, &[step])?;
        let item: String = tx.query_row("SELECT id FROM items WHERE account='旧' AND job=?1",[&job],|row|row.get(0))?;
        tx.execute("UPDATE items SET state='running',attempt=1 WHERE account='旧' AND job=?1",[&job])?;
        tx.execute("INSERT INTO effects(account,job,item,attempt,sequence,intent,receipt) VALUES ('旧',?1,?2,1,1,?3,?4)",
            params![job,item,super::journal::encode(&Effect::Batch { operation:super::journal::BatchKind::Purge,sources:vec!["old".into()],target:None })?,
            super::journal::encode(&[Receipt::Batch("已接收".into())])?])?;
        Ok(job)
    }).unwrap();
    drop(queue);
    let queue = Queue::open(
        &temporary.path().join("queue.sqlite3"),
        Guard::new(vec![]).unwrap(),
    )
    .unwrap();
    let server = MockServer::start();
    let unexpected = server.mock(|when, then| {
        when.method(POST).path("/file/batchDelete");
        then.status(500);
    });
    let read = server.mock(|when, then| {
        when.method(POST)
            .path("/task/get")
            .json_body(json!({"taskId":"已接收"}));
        then.json_body(
            json!({"success":true,"data":{"taskInfo":{"taskId":"已接收","status":"Succeed"},
            "batchFileResults":[{"fileId":"old","errCode":"0000"}]}}),
        );
    });
    queue.tick("新", fake_cloud(&server)).await.unwrap();
    read.assert_calls(0);
    queue.tick("旧", fake_cloud(&server)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(4), async {
        while queue.background("旧", &job).unwrap().done != 1 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    read.assert_calls(1);
    unexpected.assert_calls(0);
}

#[tokio::test]
async fn sync_uses_content_baselines_and_preserves_independent_target_changes() -> Result<()> {
    let (temporary, queue) = fixture();
    let root = temporary.path().join("sync");
    std::fs::create_dir(&root)?;
    let file = root.join("item.txt");
    std::fs::write(&file, b"aaaa")?;
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let hash = |bytes: &[u8]| hex::encode(Sha256::digest(bytes));
    let listing = |bytes: &[u8]| {
        let digest = hash(bytes);
        server.mock(|when, then| {
            when.method(POST).path("/file/list");
            then.json_body(json!({"success":true,"data":{"items":[{
                "fileId":"item-id","type":"file","name":"item.txt","size":4,
                "contentHash":digest,"contentHashAlgorithm":"SHA256"
            }]}}));
        })
    };
    let mut old = listing(b"aaaa");
    let payload = server.url("/payload");
    let link = server.mock(|when, then| {
        when.method(POST).path("/file/getDownloadUrl");
        then.json_body(json!({"success":true,"data":{"url":payload}}));
    });
    let bytes = server.mock(|when, then| {
        when.method(GET).path("/payload");
        then.body("bbbb");
    });
    let spec = crate::protocol::RuleSpec {
        name: "下载测试".into(),
        local: root.to_str().context("测试目录不可表示")?.into(),
        cloud: "/".into(),
        upload: false,
        interval_minutes: 15,
        stable_for: 0,
        excludes: Vec::new(),
    };
    let preview = queue
        .prepare(
            "甲",
            "会话",
            cloud.clone(),
            Draft {
                op: Operation::Sync(spec),
                sources: Vec::new(),
                target: String::new(),
            },
        )
        .await?;
    assert_eq!(preview.rows[0].decision, Decision::Skip);
    assert_eq!(preview.rows[0].note, "两端 SHA-256 一致");
    queue.write(
        "甲",
        "会话",
        "保存",
        Write::Commit {
            plan: preview.id,
            decisions: vec![Decision::Skip],
        },
    )?;
    let wait = |value: String| {
        let queue = queue.clone();
        let cloud = cloud.clone();
        async move {
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    queue.tick("甲",cloud.clone()).await?;
                    let actual: Option<String> = queue.store.read(|conn| {
                        Ok(conn.query_row("SELECT source FROM baselines WHERE account='甲' AND path='item.txt'", [], |row| row.get(0)).optional()?)
                    })?;
                    if actual.as_deref() == Some(value.as_str()) { return Ok::<_, anyhow::Error>(()); }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            }).await?
        }
    };
    let a = hash(b"aaaa");
    wait(a)
        .await
        .with_context(|| format!("初始基线未写入：{:?}", queue.state_for_test("甲").ok()))?;
    link.assert_calls(0);
    queue.drain().await?;
    queue.store.write(|tx| {
        tx.execute("UPDATE rules SET next_run=0", [])?;
        Ok(())
    })?;
    crate::sync::tick(&queue, "甲", cloud.clone()).await?;
    assert_eq!(queue.state_for_test("甲")?.tasks.len(), 1);
    assert!(queue.state_for_test("甲")?.rules[0].last_success.is_some());
    old.delete();
    let mut remote_changed = listing(b"bbbb");
    let rule_command = |queue: &Queue, id: &str, action: Action| -> Result<WriteReceipt> {
        let rule = queue
            .state_for_test("甲")?
            .rules
            .into_iter()
            .next()
            .context("规则未保存")?;
        queue.write(
            "甲",
            "会话",
            id,
            Write::Control {
                scope: Scope::Rule(rule.id),
                action,
                revision: rule.revision,
            },
        )
    };
    rule_command(&queue, "立即", Action::RunNow)?;
    let b = hash(b"bbbb");
    wait(b)
        .await
        .with_context(|| format!("变更后的基线未写入：{:?}", queue.state_for_test("甲").ok()))?;
    assert_eq!(std::fs::read(&file)?, b"bbbb");
    bytes.assert_calls(1);
    remote_changed.delete();
    let _independent = listing(b"cccc");
    std::fs::write(&file, b"dddd")?;
    rule_command(&queue, "暂停", Action::Pause)?;
    queue.tick("甲", cloud.clone()).await?;
    assert!(queue.state_for_test("甲")?.rules[0].paused);
    rule_command(&queue, "恢复", Action::Resume)?;
    let conflict =
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                queue.tick("甲", cloud.clone()).await?;
                let state = queue.state_for_test("甲")?;
                if let Some(conflict) = state.tasks.into_iter().find(|task| {
                    task.status == Status::Skipped && task.detail.contains("目标端已变化")
                }) && !state.rules[0].detail.starts_with("活动批次")
                {
                    break Ok::<_, anyhow::Error>(conflict);
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await??;
    assert_eq!(std::fs::read(&file)?, b"dddd");
    let issues = queue.page_for_test(
        "甲",
        &crate::protocol::TaskQuery {
            filter: crate::protocol::Filter::Unknown,
            rule: conflict.rule.clone(),
            ..Default::default()
        },
    )?;
    assert_eq!(issues.rules[0].breakdown, [1, 0, 0, 0, 0]);
    assert_eq!(issues.rules[0].issues, issues.tasks.len());
    assert_eq!(issues.tasks[0].id, conflict.id);
    let conflict_plan = queue
        .prepare_conflict("甲", "会话", cloud.clone(), &conflict.id)
        .await?;
    assert!(conflict_plan.rows[0].choices.contains(&Decision::Overwrite));
    assert_eq!(conflict_plan.rows[0].decision, Decision::Skip);
    queue.discard("甲", "会话", &conflict_plan.id)?;
    std::fs::rename(&root, temporary.path().join("mount-disconnected"))?;
    rule_command(&queue, "根丢失", Action::RunNow)?;
    for _ in 0..4 {
        queue.tick("甲", cloud.clone()).await?;
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(!root.exists());
    assert_eq!(
        std::fs::read(temporary.path().join("mount-disconnected/item.txt"))?,
        b"dddd"
    );
    link.assert_calls(1);
    Ok(())
}

#[tokio::test]
async fn upload_preview_shares_the_verified_destination_across_siblings() -> Result<()> {
    let (dir, queue) = fixture();
    let server = MockServer::start();
    let root = server.mock(|when, then| {
        when.path("/file/list")
            .json_body_includes(json!({"parentFileId":"/"}).to_string());
        then.json_body(
            json!({"success":true,"data":{"items":[{"fileId":"d","type":"folder","name":"docs"}]}}),
        );
    });
    let children = server.mock(|when, then| {
        when.path("/file/list")
            .json_body_includes(json!({"parentFileId":"d"}).to_string());
        then.json_body(
            json!({"success":true,"data":{"items":[{"fileId":"f","type":"file","name":"b"}]}}),
        );
    });
    let mut sources = Vec::new();
    for name in ["a", "b", "c"] {
        let path = dir.path().join(name);
        std::fs::write(&path, name)?;
        sources.push(Item {
            path: path.to_str().unwrap().into(),
            ..Default::default()
        });
    }
    let preview = queue
        .prepare(
            "a",
            "s",
            fake_cloud(&server),
            Draft {
                op: Operation::Upload,
                target: "/docs".into(),
                sources,
            },
        )
        .await?;
    assert_eq!(
        preview
            .rows
            .iter()
            .map(|r| r.decision.clone())
            .collect::<Vec<_>>(),
        [Decision::Apply, Decision::Skip, Decision::Apply]
    );
    root.assert_calls(1);
    children.assert_calls(1);
    Ok(())
}

#[tokio::test]
async fn trash_checks_late_duplicates_even_after_all_selected_ids_match() {
    let server = MockServer::start();
    let page = server.mock(|when, then| {
        when.path("/recyclebin/list");
        then.json_body(json!({"success":true,"data":{"items":[
            {"fileId":"same","name":"x","type":"file"},
            {"fileId":"same","name":"y","type":"file"}
        ]}}));
    });
    let source = Item {
        id: "same".into(),
        ..Default::default()
    };
    let cloud = fake_cloud(&server);
    let error = plan::trash_entries(cloud.personal(), &[source])
        .await
        .unwrap_err();
    assert!(error.to_string().contains("重复"));
    page.assert_calls(1);
}
