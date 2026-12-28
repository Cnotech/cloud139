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
