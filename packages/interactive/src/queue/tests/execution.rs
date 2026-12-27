use super::*;
use serde_json::Value;
use std::sync::atomic::AtomicBool;

fn listing(
    server: &MockServer,
    parent: &str,
    written: &Arc<AtomicBool>,
    before: Value,
    after: Value,
) {
    let written = written.clone();
    server.mock(|when, then| {
        when.path("/file/list")
            .json_body_includes(json!({"parentFileId":parent}).to_string());
        then.respond_with(move |_| {
            let items = if written.load(Ordering::Acquire) {
                &after
            } else {
                &before
            };
            let body = json!({"success":true,"data":{"items":items}});
            httpmock::HttpMockResponse::builder()
                .status(200)
                .body(body.to_string())
                .build()
        });
    });
}

fn mutation<'a>(
    server: &'a MockServer,
    path: &str,
    written: &Arc<AtomicBool>,
) -> httpmock::Mock<'a> {
    let written = written.clone();
    let rename = path == "/file/update";
    server.mock(|when, then| {
        when.method(POST).path(path);
        then.respond_with(move |_| {
            written.store(true, Ordering::Release);
            let body = if rename {json!({"success":true,"data":{"fileId":"src","type":"folder","parentFileId":"/","name":"assigned"}})}else{json!({"success":true,"data":{"taskId":"job","fileId":"created"}})};
            httpmock::HttpMockResponse::builder()
                .status(200)
                .body(body.to_string())
                .build()
        });
    })
}

async fn submit(
    queue: &Queue,
    cloud: Cloud139,
    draft: Draft,
    decision: Decision,
) -> Result<Option<String>> {
    let plan = queue.prepare("a", "session", cloud.clone(), draft).await?;
    assert_eq!(plan.rows.len(), 1);
    assert!(plan.rows[0].choices.contains(&decision));
    if decision == Decision::KeepBoth {
        assert_eq!(plan.rows[0].decision, Decision::Skip);
    }
    queue.write(
        "a",
        "session",
        "request",
        Write::Commit {
            plan: plan.id,
            decisions: vec![decision],
        },
    )?;
    queue.tick("a", cloud).await?;
    queue.drain().await?;
    queue.store.read(|db| {
        let (state, detail, actual): (String, String, Option<String>) =
            db.query_row("SELECT state,detail,actual FROM items", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        assert_eq!(state, "done", "{detail}");
        Ok(actual)
    })
}

#[tokio::test]
async fn copy_and_move_confirm_the_actual_target_after_a_name_collision() -> Result<()> {
    for op in [Operation::Copy, Operation::Move] {
        let (_dir, queue) = fixture();
        let server = MockServer::start();
        let written = Arc::new(AtomicBool::new(false));
        let file = |id: &str, name: &str| json!({"fileId":id,"type":"file","name":name,"size":4,"contentHash":"ab".repeat(32),"contentHashAlgorithm":"SHA256"});
        let folder = json!({"fileId":"dest","name":"dir","type":"folder"});
        let source = file("src", "x");
        let unrelated = json!({"fileId":"other","name":"other","type":"folder"});
        let unnecessary = server.mock(|when, then| {
            when.path("/file/list")
                .json_body_includes(json!({"parentFileId":"other"}).to_string());
            then.status(500);
        });
        let root = json!([unrelated, source, folder]);
        let copy = op == Operation::Copy;
        listing(
            &server,
            "/",
            &written,
            root.clone(),
            if copy {
                root
            } else {
                json!([unrelated, folder])
            },
        );
        let old = file("existing", "x");
        let new = file(if copy { "copy" } else { "src" }, "x (1)");
        listing(&server, "dest", &written, json!([old]), json!([old, new]));
        let write = mutation(
            &server,
            if copy {
                "/file/batchCopy"
            } else {
                "/file/batchMove"
            },
            &written,
        );
        let task = successful_batch(&server);
        let draft = Draft {
            op,
            sources: vec![Item {
                id: "src".into(),
                path: "/x".into(),
                ..Default::default()
            }],
            target: "/dir".into(),
        };
        let actual = submit(&queue, fake_cloud(&server), draft, Decision::KeepBoth).await?;
        assert_eq!(actual.as_deref(), Some("/dir/x (1)"));
        write.assert_calls(1);
        task.assert_calls(1);
        unnecessary.assert_calls(0);
    }
    Ok(())
}

fn successful_batch(server: &MockServer) -> httpmock::Mock<'_> {
    server.mock(|when, then| {
        when.path("/task/get").json_body(json!({"taskId":"job"}));
        let info = json!({"taskId":"job","status":"Succeed"});
        let results = json!([{"fileId":"src","errCode":"0000"}]);
        then.json_body(json!({"success":true,"data":{"taskInfo":info,"batchFileResults":results}}));
    })
}

#[tokio::test]
async fn folder_operations_record_the_confirmed_cloud_path_or_removal() -> Result<()> {
    for (op, path, target, expected) in [
        (Operation::Mkdir, "/file/create", "/new", Some("/new")),
        (Operation::Rename, "/file/update", "new", Some("/assigned")),
        (Operation::Remove, "/recyclebin/batchTrash", "", None),
        (Operation::Restore, "/recyclebin/batchRestore", "", None),
    ] {
        let (_dir, queue) = fixture();
        let server = MockServer::start();
        let written = Arc::new(AtomicBool::new(false));
        let original = json!({"fileId":"src","name":"old","type":"folder"});
        let current = json!({"fileId":if op==Operation::Mkdir{"created"}else{"src"},"name":"new","type":"folder"});
        let before = if matches!(op, Operation::Mkdir | Operation::Restore) {
            json!([])
        } else {
            json!([original])
        };
        let after = if op == Operation::Remove {
            json!([])
        } else {
            json!([current])
        };
        listing(&server, "/", &written, before, after);
        listing(&server, "src", &written, json!([]), json!([]));
        server.mock(|when, then| {
            when.path("/recyclebin/list");
            then.json_body(json!({"success":true,"data":{"items":[original]}}));
        });
        let write = mutation(&server, path, &written);
        let _task = successful_batch(&server);
        let sources = if op == Operation::Mkdir {
            vec![]
        } else {
            vec![Item {
                id: "src".into(),
                path: "/old".into(),
                dir: true,
                ..Default::default()
            }]
        };
        let draft = Draft {
            op: op.clone(),
            sources,
            target: target.into(),
        };
        let actual = submit(&queue, fake_cloud(&server), draft, Decision::Apply).await?;
        assert_eq!(actual.as_deref(), expected, "{op:?}");
        write.assert_calls(1);
    }
    Ok(())
}

#[tokio::test]
async fn empty_directory_transfers_record_created_object_and_never_replace_a_file() -> Result<()> {
    for upload in [false, true] {
        let (dir, queue) = fixture();
        let root = dir.path().canonicalize()?;
        let folder = root.join("empty");
        let server = MockServer::start();
        let written = Arc::new(AtomicBool::new(false));
        let created = json!([{"fileId":"created","name":"empty","type":"folder"}]);
        listing(
            &server,
            "/",
            &written,
            if upload { json!([]) } else { created.clone() },
            created,
        );
        listing(&server, "created", &written, json!([]), json!([]));
        let write = mutation(&server, "/file/create", &written);
        let cloud = fake_cloud(&server);
        let mut source = Item {
            dir: true,
            name: "empty".into(),
            ..Default::default()
        };
        let draft = if upload {
            std::fs::create_dir(&folder)?;
            source.path = folder.to_string_lossy().into_owned();
            Draft {
                op: Operation::Upload,
                sources: vec![source],
                target: "/".into(),
            }
        } else {
            source.id = "created".into();
            source.path = "/empty".into();
            let draft = Draft {
                op: Operation::Download,
                sources: vec![source],
                target: root.to_string_lossy().into_owned(),
            };
            std::fs::write(&folder, b"original")?;
            let conflict = queue
                .prepare("a", "session", cloud.clone(), draft.clone())
                .await?;
            assert_eq!(conflict.rows[0].choices, [Decision::Skip]);
            assert_eq!(std::fs::read(&folder)?, b"original");
            std::fs::remove_file(&folder)?;
            draft
        };
        let actual = submit(&queue, cloud, draft, Decision::Apply).await?;
        assert!(folder.is_dir());
        if upload {
            assert_eq!(actual.as_deref(), Some("created"));
            write.assert_calls(1);
        } else {
            assert_eq!(actual.as_deref(), folder.to_str());
            write.assert_calls(0);
        }
        let evidence: String = queue
            .store
            .read(|db| Ok(db.query_row("SELECT receipt FROM effects", [], |r| r.get(0))?))?;
        let id = if upload {
            "created".to_string()
        } else {
            crate::sync::local_identity(&folder)?
        };
        assert_eq!(
            serde_json::from_str::<Value>(&evidence)?,
            json!({"version":1,"data":[{"Object":id}]})
        );
    }
    Ok(())
}

#[tokio::test]
async fn restore_only_checks_a_saved_path_for_the_same_account() -> Result<()> {
    let (_dir, queue) = fixture();
    let server = MockServer::start();
    let cloud = fake_cloud(&server);
    let drive = cloud.personal();
    let original = Item {
        id: "old".into(),
        path: "/note".into(),
        name: "note".into(),
        ..Default::default()
    };
    let step = plan::basic(
        Operation::Restore,
        Item {
            id: "old".into(),
            ..Default::default()
        },
        String::new(),
        None,
    );
    queue.store.write(|tx| {
        let job = insert_job(
            tx,
            "a",
            None,
            &[plan::basic(
                Operation::Remove,
                original,
                "/note".into(),
                None,
            )],
        )?;
        tx.execute("UPDATE items SET state='done' WHERE job=?1", [job])?;
        Ok(())
    })?;
    for id in ["other", "old"] {
        let mut listing=server.mock(|when,then|{
            when.path("/file/list");
            then.json_body(json!({"success":true,"data":{"items":[{"fileId":id,"name":"note","type":"file"}]}}));
        });
        assert!(
            location::restored(&queue, "b", drive, &step)
                .await
                .is_none()
        );
        listing.assert_calls(0);
        let actual = location::restored(&queue, "a", drive, &step).await;
        assert_eq!(actual.as_deref(), (id == "old").then_some("/note"));
        listing.assert_calls(1);
        listing.delete();
    }
    Ok(())
}
