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

fn share_fixture(s: &MockServer) -> Result<Cloud139> {
    let mut cfg = Config::default();
    cfg.personal_cloud_host = Some(s.base_url());
    cfg.account = "account".into();
    cfg.authorization = "test".into();
    let cloud = Cloud139::builder(cfg)
        .test_endpoint(cloud139::TestEndpoint::loopback(&s.base_url())?)
        .build()?;
    let ok = |data: Value| json!({"code":"0","success":true,"resultCode":"0","data":data});
    s.mock(|w,t|{w.path("/user/route/qryRoutePolicy");t.json_body(json!({"success":true,"code":"0","message":"","data":{"routePolicyList":[{"modName":"shared","httpsUrl":s.url("/yun-share")}]}}));});
    s.mock(|w, t| {
        w.path_includes("/getOutLinkGeneral");
        t.json_body(ok(
            json!({"getOutLinkGeneralResp":{"outLinkGeneral":[{"ownerUserId":"owner"}]}}),
        ));
    });
    Ok(cloud)
}

#[tokio::test]
async fn shared_sources_are_checked_and_never_fall_back_to_personal_files() -> Result<()> {
    use crate::protocol::share::{Access, item};
    use cloud139::share::{ShareLink, SharePage};
    let s = MockServer::start();
    let cloud = share_fixture(&s)?;
    let ok = |data: Value| json!({"code":"0","success":true,"resultCode":"0","data":data});
    s.mock(|w,t|{w.path_includes("/getOutLinkInfoV6");t.json_body(ok(json!({"lkName":"demo","coLength":1,"caLength":0,"coLst":[{"path":"secret-resource","coID":"abc","coName":"a.txt","coSize":3}]})));});
    let dl = s.mock(|w, t| {
        w.path_includes("/dlFromOutLinkV3");
        t.json_body(ok(json!({"redrUrl":s.url("/shared-file")})));
    });
    s.mock(|w, t| {
        w.path("/shared-file");
        t.body("abc");
    });
    let written = Arc::new(AtomicBool::new(false));
    listing(
        &s,
        "/",
        &written,
        json!([]),
        json!([{"fileId":"created","name":"a.txt","type":"file","size":3}]),
    );
    let done = written.clone();
    let save = s.mock(|w, t| {
        w.path_includes("/createOuterLinkBatchOprTask");
        t.respond_with(move |_| {
            done.store(true, Ordering::Release);
            httpmock::HttpMockResponse::builder()
                .status(200)
                .body(
                    json!({"code":"0","success":true,"resultCode":"0","data":{"taskID":"task"}})
                        .to_string(),
                )
                .build()
        });
    });
    s.mock(|w,t|{w.path_includes("/queryBatchOprTaskDetail");t.json_body(ok(json!({"batchOprTask":{"taskID":"task","taskStatus":2},"contentList":{"idRspInfo":[{"reason":"0000","rstId":"created"}]}})));});
    let access = Access {
        input: "https://caiyun.139.com/w/i/hiddenlink".into(),
        code: Some("9q3x".into()),
    };
    let link = ShareLink::parse(&access.input, access.code.as_deref())?;
    let list = cloud
        .personal()
        .open_share(&link, "/", SharePage::default())
        .await?;
    let source = item(&list.items[0]);
    for (op, lost) in [
        (Operation::Download, true),
        (Operation::Download, false),
        (Operation::SaveShare, false),
    ] {
        let (tmp, queue) = fixture();
        let draft = Draft {
            op: op.clone(),
            sources: vec![source.clone()],
            target: if op == Operation::Download {
                tmp.path().to_string_lossy().into_owned()
            } else {
                "/".into()
            },
        };
        let mut changed = draft.clone();
        changed.sources[0].id = "replaced".into();
        assert!(
            queue
                .prepare_share("a", "s", cloud.clone(), changed, access.clone())
                .await
                .is_err()
        );
        let plan = queue
            .prepare_share("a", "s", cloud.clone(), draft, access.clone())
            .await?;
        let submit = Write::Commit {
            plan: plan.id,
            decisions: vec![Decision::Apply],
        };
        assert!(queue.write("a", "other", "req", submit.clone()).is_err());
        queue.write("a", "s", "req", submit.clone())?;
        queue.write("a", "s", "req", submit)?;
        queue.discard_session("s");
        if lost {
            queue.suspend();
        }
        queue.tick("a", cloud.clone()).await?;
        queue.drain().await?;
        queue.store.read(|db| {
            let (step, state, detail): (String, String, String) =
                db.query_row("SELECT step,state,detail FROM items", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
            assert!(
                !["hiddenlink", "9q3x", "secret-resource"]
                    .iter()
                    .any(|s| step.contains(s))
            );
            assert_eq!(state, if lost { "failed" } else { "done" }, "{detail}");
            Ok(())
        })?;
        if op == Operation::Download && !lost {
            assert_eq!(std::fs::read(tmp.path().join("a.txt"))?, b"abc");
        }
    }
    dl.assert_calls(1);
    save.assert_calls(1);
    Ok(())
}

#[tokio::test]
async fn shared_directory_preserves_empty_children_and_skips_existing_files() -> Result<()> {
    use crate::protocol::share::{Access, item};
    use cloud139::share::{ShareLink, SharePage};
    let s = MockServer::start();
    let cloud = share_fixture(&s)?;
    let ok = |data: Value| json!({"code":"0","success":true,"resultCode":"0","data":data});
    for (parent, folders, files) in [
        (
            "root",
            json!([{"caID":"d","caName":"目录","path":"dir"}]),
            json!([{"coID":"skip","coName":"保留.txt","path":"skip","coSize":3}]),
        ),
        (
            "d",
            json!([{"caID":"empty","caName":"空","path":"empty"}]),
            json!([{"coID":"f","coName":"内容.txt","path":"file","coSize":3}]),
        ),
        ("empty", json!([]), json!([])),
    ] {
        let listing = json!({"lkName":"示例","caLength":folders.as_array().unwrap().len(),"caLst":folders,
            "coLength":files.as_array().unwrap().len(),"coLst":files});
        s.mock(|w, t| {
            w.path_includes("/getOutLinkInfoV6")
                .json_body_includes(json!({"getOutLinkInfoReq":{"pCaID":parent}}).to_string());
            t.json_body(ok(listing));
        });
    }
    let dl = s.mock(|w, t| {
        w.path_includes("/dlFromOutLinkV3").json_body_includes(
            json!({"dlFromOutLinkReqV3":{"coIDLst":{"item":["file"]}}}).to_string(),
        );
        t.json_body(ok(json!({"redrUrl":s.url("/shared-file")})));
    });
    s.mock(|w, t| {
        w.path("/shared-file");
        t.body("abc");
    });
    let access = Access {
        input: "https://caiyun.139.com/w/i/Example".into(),
        code: None,
    };
    let link = ShareLink::parse(&access.input, None)?;
    let list = cloud
        .personal()
        .open_share(&link, "/", SharePage::default())
        .await?;
    let (tmp, queue) = fixture();
    let root = tmp.path().canonicalize()?;
    std::fs::write(root.join("保留.txt"), "原始")?;
    let draft = Draft {
        op: Operation::Download,
        sources: list.items.iter().map(item).collect(),
        target: root.to_string_lossy().into_owned(),
    };
    assert!(
        queue
            .prepare("a", "s", cloud.clone(), draft.clone())
            .await
            .is_err()
    );
    let plan = queue
        .prepare_share("a", "s", cloud.clone(), draft, access)
        .await?;
    assert_eq!(plan.rows.len(), 4);
    assert_eq!(plan.rows[1].decision, Decision::Skip);
    assert!(!root.join("目录").exists());
    dl.assert_calls(0);
    queue.write(
        "a",
        "s",
        "req",
        Write::Commit {
            plan: plan.id,
            decisions: plan.rows.into_iter().map(|r| r.decision).collect(),
        },
    )?;
    queue.discard_session("s");
    for _ in 0..4 {
        queue.tick("a", cloud.clone()).await?;
        queue.drain().await?;
    }
    assert_eq!(std::fs::read_to_string(root.join("保留.txt"))?, "原始");
    assert!(root.join("目录/空").is_dir());
    assert_eq!(std::fs::read(root.join("目录/内容.txt"))?, b"abc");
    dl.assert_calls(1);
    Ok(())
}
