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
    let job = queue.store.write(|tx| {
        let job = insert_job(tx, "a", None, &[step])?;
        tx.execute(
            "INSERT INTO requests(account,id,fingerprint,job) VALUES ('a','original','test',?1)",
            [&job],
        )?;
        Ok(job)
    })?;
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
        let progress = queue.purge_progress("a", &job)?;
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
    let result = queue.purge_progress("a", &job)?;
    assert_eq!(result.unknown, 1);
    assert!(result.issues[0].contains("结果未确认"));
    let receipt = queue.write(
        "a",
        "s",
        "query",
        Write::RecheckPurge {
            request: "original".into(),
        },
    )?;
    assert_eq!(receipt, WriteReceipt::Purge(job.clone()));
    queue.tick("a", cloud).await?;
    queue.drain().await?;
    assert_eq!(queue.purge_progress("a", &job)?.done, 1);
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
    let work = queue.store.read(|db| scheduler::works(db, "a"))?.remove(0);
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
