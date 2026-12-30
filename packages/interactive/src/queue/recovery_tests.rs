use super::{
    tests::{fake_cloud, fixture},
    *,
};
use crate::protocol::Write;
use httpmock::prelude::*;
use serde_json::json;

#[tokio::test]
async fn ambiguous_receipt_rechecks_with_backoff_without_repeating_write() -> Result<()> {
    let (_dir, queue) = fixture();
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let _entries=server.mock(|when,then|{
        when.method(POST).path("/recyclebin/list");
        then.json_body(json!({"success":true,"data":{"items":[{"fileId":"a","type":"file","name":"a","remainingTime":1}]}}));
    });
    let write = server.mock(|when, then| {
        when.method(POST).path("/file/batchDelete");
        then.json_body(json!({"success":true,"data":{"taskId":"one"}}));
    });
    let mut reads=server.mock(|when,then|{
        when.method(POST).path("/task/get").json_body(json!({"taskId":"one"}));
        then.json_body(json!({"success":true,"data":{"taskInfo":{"taskId":"one","status":"PartialSucceed"},"batchFileResults":[]}}));
    });
    let step = plan::basic(
        Operation::Purge,
        Item {
            id: "a".into(),
            name: "a".into(),
            ..Default::default()
        },
        String::new(),
        None,
    );
    let job = queue.store.write(|tx| insert_job(tx, "a", None, &[step]))?;
    for i in 0..=3 {
        queue.tick("a", cloud.clone()).await?;
        queue.drain().await?;
        let (phase, checks, at) = queue.store.read(|db| {
            Ok(
                db.query_row("SELECT state,checks,retry_at FROM items", [], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i32>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })?,
            )
        })?;
        assert_eq!(checks, i);
        assert_eq!(phase, if i == 3 { "unknown" } else { "recheck" });
        let progress = queue.background("a", &job)?;
        assert_eq!(progress.checking, usize::from(i < 3));
        assert_eq!(progress.pending, usize::from(i < 3));
        if i == 1 || i == 2 {
            assert!(at >= now() + if i == 1 { 0 } else { 3 });
            queue.store.write(|tx| {
                tx.execute("UPDATE items SET retry_at=0", [])?;
                Ok(())
            })?;
        }
    }
    write.assert_calls(1);
    reads.assert_calls(4);
    reads.delete();
    let confirmed=server.mock(|when,then|{
        when.method(POST).path("/task/get").json_body(json!({"taskId":"one"}));
        then.json_body(json!({"success":true,"data":{"taskInfo":{"taskId":"one","status":"Succeed"},"batchFileResults":[{"fileId":"a","errCode":"0000"}]}}));
    });
    assert!(queue.state_for_test("a")?.tasks.is_empty());
    let result = queue
        .page("a", &Default::default(), Some(&(job.clone(), 0)))?
        .totals
        .background
        .remove(0);
    assert_eq!(result.unknown, 1);
    assert!(result.issues[0].contains("结果未确认"));
    let receipt = queue.write(
        "a",
        "s",
        "query",
        Write::RecheckBackground { job: job.clone() },
    )?;
    assert_eq!(receipt, WriteReceipt::Background(job.clone()));
    queue.tick("a", cloud).await?;
    queue.drain().await?;
    assert_eq!(queue.background("a", &job)?.done, 1);
    assert!(queue.state_for_test("a")?.tasks.is_empty());
    confirmed.assert_calls(1);
    write.assert_calls(1);
    Ok(())
}

#[tokio::test]
async fn copy_uses_unique_new_object_not_existing_namesake() -> Result<()> {
    let (_dir, queue) = fixture();
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let hash = "ab".repeat(32);
    let file = |id: &str, name: &str| json!({"fileId":id,"type":"file","name":name,"size":4,"contentHash":hash,"contentHashAlgorithm":"SHA256"});
    let listing = |items: serde_json::Value| {
        server.mock(|when, then| {
            when.method(POST).path("/file/list");
            then.json_body(json!({"success":true,"data":{"items":items}}));
        })
    };
    let old = file("old", "a.txt");
    let mut initial = listing(json!([old]));
    let mut step = plan::basic(
        Operation::Copy,
        Item {
            id: "source".into(),
            name: "a.txt".into(),
            size: Some(4),
            ..Default::default()
        },
        "/a.txt".into(),
        None,
    );
    step.destination_id = Some("/".into());
    step.decision = Decision::KeepBoth;
    queue.store.write(|tx| {
        insert_job(tx, "a", None, &[step])?;
        tx.execute(
            "UPDATE items SET copy_before=?1",
            [json!([hash, ["old"]]).to_string()],
        )?;
        Ok(())
    })?;
    let work = queue
        .store
        .read(|db| scheduler::works_for_test(db, "a"))?
        .remove(0);
    assert!(
        location::copied(&queue, "a", cloud.personal(), &work)
            .await
            .is_err()
    );
    initial.delete();
    let new = file("new", "a (1).txt");
    let mut unique = listing(json!([old, new]));
    assert_eq!(
        location::copied(&queue, "a", cloud.personal(), &work).await?,
        "/a (1).txt"
    );
    unique.delete();
    let _ambiguous = listing(json!([old, new, file("other", "a (2).txt")]));
    assert!(
        location::copied(&queue, "a", cloud.personal(), &work)
            .await
            .is_err()
    );
    Ok(())
}

use super::journal::{BatchItem, Event, Receipt, Step as Effect};
use super::{
    record::record,
    recover::{Recovery, recover},
};

fn running(queue: &Queue, step: Step) -> Result<Work> {
    queue.runtime.lock().unwrap().active_account = Some("a".into());
    queue.store.write(|tx| {
        let job = insert_job(tx, "a", None, &[step])?;
        tx.execute("UPDATE items SET state='running' WHERE job=?1", [&job])?;
        Ok(scheduler::works_for_test(tx, "a")?
            .into_iter()
            .find(|w| w.job == job)
            .unwrap())
    })
}

#[tokio::test]
async fn published_download_requires_digest_and_no_staging_file_or_matching_directory_id()
-> Result<()> {
    let (dir, queue) = fixture();
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let root = dir.path().canonicalize()?;
    let path = root.join("目标");
    let temporary = root.join("临时");
    let target = path.to_string_lossy().into_owned();
    let step = plan::basic(Operation::Download, Item::default(), target.clone(), None);
    let work = running(&queue, step.clone())?;
    let check = || recover(&queue, "a", cloud.personal(), &work);
    assert!(matches!(check().await?, Recovery::Unknown));
    std::fs::write(&path, b"ok")?;
    std::fs::write(&temporary, b"ok")?;
    record(
        &queue,
        "a",
        &work,
        Event::Intent(Effect::Publish {
            path: path.clone(),
            temporary: temporary.clone(),
            sha256: hex::encode(cloud139::download::FileVersion::read(&path).await?.sha256()),
        }),
    )?;
    assert!(matches!(check().await?, Recovery::Unknown));
    std::fs::remove_file(&temporary)?;
    assert!(matches!(check().await?, Recovery::Done(Some(p)) if p==target));
    std::fs::write(&path, b"changed")?;
    assert!(matches!(check().await?, Recovery::Unknown));

    std::fs::remove_file(&path)?;
    std::fs::create_dir(&path)?;
    let mut folder = step;
    folder.source.dir = true;
    let work = running(&queue, folder)?;
    let check = || recover(&queue, "a", cloud.personal(), &work);
    record(
        &queue,
        "a",
        &work,
        Event::Intent(Effect::Publish {
            path: path.clone(),
            temporary: path.clone(),
            sha256: String::new(),
        }),
    )?;
    assert!(matches!(check().await?, Recovery::Unknown));
    record(
        &queue,
        "a",
        &work,
        Event::Receipt(Receipt::Object(crate::sync::local_identity(&path)?)),
    )?;
    assert!(matches!(check().await?, Recovery::Done(Some(p)) if p==target));
    std::fs::rename(&path, &temporary)?;
    std::fs::create_dir(&path)?;
    assert!(matches!(check().await?, Recovery::Unknown));
    Ok(())
}

#[tokio::test]
async fn recovered_upload_validates_parent_object_size_and_hash_before_accepting_actual_name()
-> Result<()> {
    let (dir, queue) = fixture();
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let hash = "ab".repeat(32);
    let local = dir.path().canonicalize()?.join("file");
    std::fs::write(&local, b"data")?;
    let mut step = plan::basic(
        Operation::Upload,
        Item {
            path: local.to_string_lossy().into_owned(),
            ..Default::default()
        },
        "/file".into(),
        None,
    );
    step.destination_id = Some("/".into());
    step.hash = Some(hash.clone());
    let work = running(&queue, step.clone())?;
    let check = || recover(&queue, "a", cloud.personal(), &work);
    record(
        &queue,
        "a",
        &work,
        Event::Intent(Effect::Upload {
            parent: "/".into(),
            name: "file".into(),
            size: 4,
            sha256: hash.clone(),
        }),
    )?;
    assert!(matches!(check().await?, Recovery::Unknown));
    record(
        &queue,
        "a",
        &work,
        Event::Receipt(Receipt::Upload {
            id: "new".into(),
            completed: false,
        }),
    )?;
    let listing = |id: &str, size: u64, digest: &str| {
        server.mock(|when,then|{
        when.path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[{"fileId":id,"type":"file","name":"file (1)","size":size,"contentHash":digest,"contentHashAlgorithm":"SHA256"}]}}));
    })
    };
    for (id, size, digest) in [
        ("other", 4, hash.as_str()),
        ("new", 5, &hash),
        ("new", 4, &"cd".repeat(32)),
    ] {
        let mut listed = listing(id, size, digest);
        assert!(matches!(check().await?, Recovery::Unknown));
        listed.delete();
    }
    let _listed = listing("new", 4, &hash);
    assert!(matches!(check().await?,Recovery::Done(Some(p)) if p=="/file (1)"));
    for parent in ["/", "replaced"] {
        record(
            &queue,
            "a",
            &work,
            Event::Intent(Effect::CompleteUpload {
                parent: parent.into(),
                id: "new".into(),
                size: 4,
                sha256: hash.clone(),
            }),
        )?;
        if parent == "/" {
            assert!(matches!(check().await?,Recovery::Done(Some(p)) if p=="/file (1)"));
        } else {
            assert!(check().await.is_err());
        }
    }
    Ok(())
}

#[tokio::test]
async fn overwrite_needs_both_backup_removal_and_verified_new_content() -> Result<()> {
    let (dir, queue) = fixture();
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let hash = "ab".repeat(32);
    let local = dir.path().canonicalize()?.join("file");
    std::fs::write(&local, b"data")?;
    let mut step = plan::basic(
        Operation::Upload,
        Item {
            path: local.to_string_lossy().into_owned(),
            ..Default::default()
        },
        "/file".into(),
        None,
    );
    step.destination_id = Some("/".into());
    step.existing_id = Some("old".into());
    step.decision = Decision::Overwrite;
    step.hash = Some(hash.clone());
    let work = running(&queue, step)?;
    let check = || recover(&queue, "a", cloud.personal(), &work);
    let intent = |effect| record(&queue, "a", &work, Event::Intent(effect));
    intent(Effect::Upload {
        parent: "/".into(),
        name: ".cloud139-upload-stage".into(),
        size: 4,
        sha256: hash.clone(),
    })?;
    record(
        &queue,
        "a",
        &work,
        Event::Receipt(Receipt::Upload {
            id: "new".into(),
            completed: true,
        }),
    )?;
    assert!(
        intent(Effect::Rename {
            id: "other".into(),
            name: "file".into()
        })
        .is_err()
    );
    intent(Effect::Rename {
        id: "old".into(),
        name: ".cloud139-backup-file".into(),
    })?;
    intent(Effect::Rename {
        id: "new".into(),
        name: "file".into(),
    })?;
    assert!(matches!(check().await?, Recovery::Unknown));
    intent(Effect::Batch {
        operation: super::journal::BatchKind::Remove,
        sources: vec!["old".into()],
        target: None,
    })?;
    assert!(matches!(check().await?, Recovery::Unknown));
    record(
        &queue,
        "a",
        &work,
        Event::Receipt(Receipt::BatchResults(vec![BatchItem::Done])),
    )?;
    for (id, digest, ok) in [
        ("other", hash.as_str(), false),
        ("new", &"cd".repeat(32), false),
        ("new", &hash, true),
    ] {
        let mut listing=server.mock(|when,then|{
            when.path("/file/list");
            then.json_body(json!({"success":true,"data":{"items":[{"fileId":id,"type":"file","name":"file","size":4,"contentHash":digest,"contentHashAlgorithm":"SHA256"}]}}));
        });
        match check().await? {
            Recovery::Done(Some(p)) => assert!(ok && p == "/file"),
            Recovery::Unknown => assert!(!ok),
            _ => panic!("覆盖恢复状态错误"),
        }
        listing.delete();
    }
    Ok(())
}

#[tokio::test]
async fn rename_mkdir_and_batch_recovery_require_matching_evidence() -> Result<()> {
    let (_dir, queue) = fixture();
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let _listing = server.mock(|when, then| {
        when.path("/file/list");
        then.json_body(
            json!({"success":true,"data":{"items":[{"fileId":"a","name":"new","type":"folder"}]}}),
        );
    });
    for op in [
        Operation::Mkdir,
        Operation::Upload,
        Operation::Rename,
        Operation::Copy,
        Operation::Move,
        Operation::Restore,
    ] {
        let source = Item {
            id: "a".into(),
            name: "old".into(),
            path: "/old".into(),
            dir: true,
            ..Default::default()
        };
        let work = running(&queue, plan::basic(op.clone(), source, "/new".into(), None))?;
        let check = || recover(&queue, "a", cloud.personal(), &work);
        let intent = |effect| record(&queue, "a", &work, Event::Intent(effect));
        let receipt = |r| record(&queue, "a", &work, Event::Receipt(r));
        match op {
            Operation::Mkdir | Operation::Upload => {
                intent(Effect::Mkdir {
                    parent: "/".into(),
                    name: "new".into(),
                })?;
                receipt(Receipt::Object("different".into()))?;
                assert!(matches!(check().await?, Recovery::Unknown));
                receipt(Receipt::Object("a".into()))?;
            }
            Operation::Rename => intent(Effect::Rename {
                id: "a".into(),
                name: "new".into(),
            })?,
            _ => {
                intent(Effect::Batch {
                    operation: match op {
                        Operation::Move => super::journal::BatchKind::Move,
                        Operation::Restore => super::journal::BatchKind::Restore,
                        _ => super::journal::BatchKind::Copy,
                    },
                    sources: vec!["a".into()],
                    target: None,
                })?;
                if op == Operation::Move {
                    assert!(matches!(check().await?,Recovery::Done(Some(p)) if p=="/new"));
                }
                receipt(Receipt::BatchResults(vec![BatchItem::Failed]))?;
                assert!(matches!(check().await?, Recovery::Failed));
                receipt(Receipt::BatchResults(vec![BatchItem::Done]))?;
            }
        }
        if op == Operation::Restore {
            assert!(matches!(check().await?, Recovery::Done(None)));
            continue;
        }
        let expected = if op == Operation::Upload { "a" } else { "/new" };
        assert!(
            matches!(check().await?,Recovery::Done(Some(p)) if p==expected),
            "{op:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn damaged_evidence_never_replays_a_write_or_discards_the_original() -> Result<()> {
    let server = MockServer::start();
    let writes = server.mock(|when, then| {
        when.method(POST);
        then.status(500);
    });
    for raw in [
        "{",
        r#"{"version":2,"data":{"Mkdir":{"parent":"a","name":"b"}}}"#,
    ] {
        let (_dir, queue) = fixture();
        let step = plan::basic(Operation::Upload, Item::default(), "target".into(), None);
        queue.store.write(|tx| {
            insert_job(tx, "a", None, &[step])?;
            tx.execute("UPDATE items SET state='recheck',attempt=1", [])?;
            tx.execute(
                "INSERT INTO effects(account,job,item,attempt,sequence,intent)
                SELECT account,job,id,attempt,1,?1 FROM items",
                [raw],
            )?;
            Ok(())
        })?;
        queue.tick("a", fake_cloud(&server)).await?;
        queue.drain().await?;
        let state = queue.state_for_test("a")?;
        let task = &state.tasks[0];
        assert_eq!(task.status, crate::protocol::Status::Unknown);
        assert_eq!(task.detail, crate::store::InvalidRecord::EVIDENCE.0);
        let saved: String = queue
            .store
            .read(|db| Ok(db.query_row("SELECT intent FROM effects", [], |row| row.get(0))?))?;
        assert_eq!(saved, raw);
    }
    writes.assert_calls(0);
    Ok(())
}
