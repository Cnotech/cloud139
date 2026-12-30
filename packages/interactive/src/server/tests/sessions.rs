use super::*;
use crate::protocol::{
    Decision, Draft, Filter, Item, LoginStatus, LoginToken, Operation, TaskQuery,
};

pub(super) struct Session {
    pub(super) stream: TcpStream,
    pub(super) backend: Backend,
    pub(super) identity: watch::Sender<account::Identity>,
    _workers: JoinSet<Result<()>>,
    _dir: tempfile::TempDir,
}

impl Session {
    pub(super) async fn open(mock: &MockServer) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let guard = Guard::new(vec![dir.path().join("config")])?;
        let backend = Backend {
            queue: Queue::open(&dir.path().join("db"), guard.clone())?,
            guard,
            config: dir.path().join("config"),
            shutdown: watch::Sender::new(false),
            login: Arc::new(Semaphore::new(1)),
        };
        let (identity, rx) = watch::channel(account::Identity {
            epoch: 1,
            status: Account::Ready,
            cloud: Some(cloud(mock)?),
            key: "alice".into(),
            quota: Default::default(),
        });
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let mut stream = TcpStream::connect(listener.local_addr()?).await?;
        let mut workers = JoinSet::new();
        workers.spawn(session::serve(
            listener.accept().await?.0,
            backend.clone(),
            rx,
            "test".into(),
        ));
        assert!(matches!(
            receive(&mut stream).await?.event,
            Event::Snapshot {
                account: Account::Ready,
                ..
            }
        ));
        Ok(Self {
            stream,
            backend,
            identity,
            _workers: workers,
            _dir: dir,
        })
    }

    pub(super) async fn send(&mut self, request: Request) -> Result<()> {
        let epoch = self.identity.borrow().epoch;
        wire::send(&mut self.stream, &Command { epoch, request }).await
    }

    pub(super) async fn request(&mut self, request: Request) -> Result<Event> {
        self.send(request).await?;
        timeout(Duration::from_secs(6), async {
            loop {
                match receive(&mut self.stream).await?.event {
                    Event::Snapshot { .. } | Event::Heartbeat => continue,
                    event => return Ok(event),
                }
            }
        })
        .await?
    }

    pub(super) async fn browse(&mut self, view: u64, query: View, page: u32) -> Result<Event> {
        self.request(Request::Browse {
            folders_only: false,
            local_filter: None,
            view,
            query,
            page,
            directory_id: None,
            order: Default::default(),
        })
        .await
    }
}

#[tokio::test]
async fn local_pages_are_sorted_filtered_and_bound_to_the_original_view() -> Result<()> {
    let server = MockServer::start();
    let mut s = Session::open(&server).await?;
    let root = s.backend.config.parent().unwrap().canonicalize()?;
    let dir = root.join("files");
    std::fs::create_dir(&dir)?;
    std::fs::create_dir(dir.join("子目录"))?;
    for i in 0..100 {
        std::fs::write(dir.join(format!("{i:02}")), b"file")?;
    }
    let query = View::Local(dir.to_string_lossy().into_owned());
    let Event::Page {
        items, total, more, ..
    } = s.browse(1, query.clone(), 1).await?
    else {
        panic!("缺少本地页")
    };
    assert_eq!(total, Some(101));
    assert!(more && items.len() == 100 && items[0].dir);
    assert_eq!(items[1].name, "00");
    assert_eq!(items[1].size, Some(4));
    std::fs::write(dir.join("100"), b"later")?;
    assert!(matches!(
        s.browse(1, View::Trash, 2).await?,
        Event::PageError { view: 1, .. }
    ));
    assert!(
        matches!(s.browse(1,query.clone(),2).await?,Event::Page{items,more:false,..} if items.len()==1 && items[0].name=="99")
    );
    assert!(matches!(
        s.browse(1, query, 3).await?,
        Event::PageError { .. }
    ));
    std::fs::write(&s.backend.config, b"protected")?;
    assert!(
        matches!(s.browse(2,View::Local(root.to_string_lossy().into_owned()),1).await?,Event::Page{items,..} if !items.iter().any(|i|i.name=="config") && items.iter().any(|i|i.name=="files"))
    );
    Ok(())
}

#[tokio::test]
async fn local_picker_filters_snapshot_before_paging_and_keeps_original_cursor() -> Result<()> {
    let server = MockServer::start();
    let mut s = Session::open(&server).await?;
    let dir = s
        .backend
        .config
        .parent()
        .unwrap()
        .canonicalize()?
        .join("source");
    std::fs::create_dir(&dir)?;
    for i in 0..103 {
        std::fs::create_dir(dir.join(format!("资料-{i:03}")))?;
    }
    std::fs::write(dir.join("资料.txt"), b"file")?;
    let browse = |page, filter: Option<(u64, &str)>| Request::Browse {
        view: 1,
        page,
        query: View::Local(dir.to_string_lossy().into_owned()),
        directory_id: None,
        folders_only: true,
        order: Default::default(),
        local_filter: filter.map(|(view, keyword)| crate::protocol::LocalFilter {
            view,
            keyword: keyword.into(),
        }),
    };
    assert!(matches!(
        s.request(browse(1, None)).await?,
        Event::Page {
            total: Some(103),
            more: true,
            ..
        }
    ));
    std::fs::create_dir(dir.join("资料-103"))?;
    assert!(
        matches!(s.request(browse(1,Some((2,"zl-10")))).await?,Event::Page{view:2,total:Some(3),items,..} if items[2].name=="资料-102")
    );
    assert!(matches!(
        s.request(browse(1, Some((3, "ziliao")))).await?,
        Event::Page {
            view: 3,
            total: Some(103),
            more: true,
            ..
        }
    ));
    assert!(
        matches!(s.request(browse(2,Some((3,"ziliao")))).await?,Event::Page{view:3,more:false,items,..} if items.len()==3)
    );
    assert!(
        matches!(s.request(browse(2,None)).await?,Event::Page{view:1,more:false,items,..} if items.len()==3)
    );
    Ok(())
}

#[tokio::test]
async fn trash_pages_reject_repeated_cursors_without_losing_cached_page() -> Result<()> {
    let server = MockServer::start();
    for (cursor, next) in [(None, "a"), (Some("a"), "b"), (Some("b"), "a")] {
        server.mock(|when, then| {
            when.path("/recyclebin/list")
                .json_body_includes(json!({"pageInfo":{"pageCursor":cursor}}).to_string());
            let entry = json!({"fileId":next,"type":"file","name":"gone","remainingTime":1});
            then.json_body(json!({"success":true,"data":{"items":[entry],"nextPageCursor":next}}));
        });
    }
    let mut s = Session::open(&server).await?;
    for page in [1, 2, 3, 2] {
        let event = s.browse(3, View::Trash, page).await?;
        if page != 3 {
            assert!(
                matches!(event,Event::Page{items,more:true,..} if items[0].id==if page==1 {"a"} else {"b"} && items[0].remaining_days.is_some())
            );
        } else {
            assert!(matches!(event,Event::PageError{message,..} if message.contains("游标重复")));
        }
    }

    Ok(())
}

#[tokio::test]
async fn selected_search_result_must_still_be_unique_and_unchanged() -> Result<()> {
    let server = MockServer::start();
    let mut s = Session::open(&server).await?;
    let file = |id: &str, size: u64| json!({"name":"x","fileId":id,"type":"file","size":size});
    for rows in [
        json!([]),
        json!([file("a", 3)]),
        json!([file("a", 2), file("b", 2)]),
        json!([file("a", 2)]),
    ] {
        let mut listing = server.mock(|when, then| {
            when.path("/file/list");
            then.json_body(json!({"success":true,"data":{"items":rows}}));
        });
        let draft = Draft {
            op: Operation::Remove,
            target: String::new(),
            sources: vec![Item {
                id: "search:1:1:0".into(),
                name: "x".into(),
                path: "/x".into(),
                size: Some(2),
                ..Default::default()
            }],
        };
        let event = s.request(Request::Prepare(draft)).await?;
        if rows == json!([file("a", 2)]) {
            assert!(matches!(event,Event::Preview(plan) if plan.rows[0].source.id=="a"));
        } else {
            assert!(matches!(event,Event::Error(message) if message.contains("搜索结果")));
        }
        listing.delete();
    }
    Ok(())
}

#[tokio::test]
async fn cancelled_previews_cannot_commit_and_receipt_lookup_preserves_job() -> Result<()> {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[]}}));
    });
    let mut s = Session::open(&server).await?;
    let prepare = |target: &str| {
        Request::Prepare(Draft {
            op: Operation::Mkdir,
            target: target.into(),
            sources: vec![],
        })
    };
    assert!(
        matches!(s.request(prepare("/")).await?,Event::Error(m) if m.contains("创建前检查失败"))
    );
    assert!(
        matches!(s.request(Request::PrepareConflict{task:"missing".into()}).await?,Event::Error(m) if m.contains("预览失败"))
    );
    for cancel in [true, false] {
        let Event::Preview(plan) = s.request(prepare("/new")).await? else {
            panic!("应收到预览")
        };
        let page = Request::PreviewPage {
            plan: plan.id.clone(),
            offset: 0,
        };
        assert!(
            matches!(s.request(page.clone()).await?,Event::PreviewPage{rows,..} if rows[0].target=="/new")
        );
        if cancel {
            assert!(matches!(
                s.request(Request::CancelPrepare).await?,
                Event::PrepareCancelled
            ));
        } else {
            s.send(Request::Discard(plan.id)).await?;
        }
        assert!(matches!(s.request(page).await?,Event::Error(m) if m.contains("失效")));
    }
    assert!(
        s.backend
            .queue
            .state_for_test("alice")?
            .totals
            .background
            .is_empty()
    );
    let Event::Preview(plan) = s.request(prepare("/new")).await? else {
        panic!("应收到预览")
    };
    let commit = Request::Write {
        id: "create".into(),
        write: Write::Commit {
            plan: plan.id,
            decisions: vec![Decision::Apply],
        },
    };
    let mut jobs = Vec::new();
    for req in [commit.clone(), commit, Request::Lookup("create".into())] {
        let Event::Receipt {
            accepted: true,
            background: Some(record),
            ..
        } = s.request(req).await?
        else {
            panic!("应返回后台操作回执")
        };
        jobs.push(record.job);
    }
    assert!(jobs.iter().all(|j| j == &jobs[0]));
    assert!(matches!(
        s.request(Request::Lookup("other".into())).await?,
        Event::Receipt {
            accepted: false,
            background: None,
            ..
        }
    ));
    s.send(Request::BackgroundPage(Some((jobs[0].clone(), 0))))
        .await?;
    timeout(Duration::from_secs(5), async {
        loop {
            if let Event::Snapshot { state, .. } = receive(&mut s.stream).await?.event {
                assert_eq!(state.totals.background.len(), 1);
                if state.totals.background[0].offset == Some(0) {
                    return Ok::<_, anyhow::Error>(());
                }
            }
        }
    })
    .await??;
    let query = TaskQuery {
        filter: Filter::Upload,
        ..Default::default()
    };
    s.send(Request::Tasks(query.clone())).await?;
    assert!(
        matches!(receive(&mut s.stream).await?.event,Event::Snapshot{state,..} if state.totals.query==query && state.tasks.is_empty())
    );
    assert!(matches!(
        s.request(Request::Shutdown).await?,
        Event::ServerStopping
    ));
    assert!(*s.backend.shutdown.borrow());
    Ok(())
}

#[tokio::test]
async fn login_contention_cancellation_and_invalid_tokens_never_replace_config() -> Result<()> {
    let server = MockServer::start();
    let mut s = Session::open(&server).await?;
    let permit = s.backend.login.clone().acquire_owned().await?;
    let token = || Some(LoginToken("invalid!".into()));
    assert!(
        matches!(s.request(Request::Login{id:1,token:token()}).await?,Event::Login{id:1,status:LoginStatus::Failed(m)} if m.contains("另一终端"))
    );
    s.send(Request::Login {
        id: 2,
        token: token(),
    })
    .await?;
    s.send(Request::LoginCancel).await?;
    s.send(Request::SaveLogin(2)).await?;
    // 取消和迟到的保存请求均不产生登录事件。
    assert!(matches!(
        s.request(Request::CancelPrepare).await?,
        Event::PrepareCancelled
    ));
    drop(permit);
    s.identity.send_modify(|user| {
        user.epoch += 1;
        user.status = Account::Missing;
        user.cloud = None;
        user.key.clear();
    });
    assert!(matches!(
        receive(&mut s.stream).await?.event,
        Event::Snapshot {
            account: Account::Missing,
            ..
        }
    ));
    assert!(
        matches!(s.request(Request::Login{id:4,token:token()}).await?,Event::Login{id:4,status:LoginStatus::Failed(m)} if m.contains("Token"))
    );
    assert!(!s.backend.config.exists());
    Ok(())
}

#[tokio::test]
async fn preview_resolves_search_and_selected_siblings_in_one_pass() -> Result<()> {
    let server = MockServer::start();
    let mut s = Session::open(&server).await?;
    let listing = server.mock(|when, then| {
        when.path("/file/list");
        then.json_body(json!({"success":true,"data":{"items":[
          {"name":"x","fileId":"a","type":"file","size":2},
          {"name":"y","fileId":"b","type":"file","size":2},
          {"name":"z","fileId":"c","type":"file","size":2}
        ]}}));
    });
    let draft = Draft {
        op: Operation::Remove,
        target: String::new(),
        sources: [("y", "search:1:1:1"), ("z", "c"), ("x", "search:1:1:0")]
            .into_iter()
            .map(|(name, id)| Item {
                id: id.into(),
                name: name.into(),
                path: format!("/{name}"),
                size: Some(2),
                ..Default::default()
            })
            .collect(),
    };
    let Event::Preview(plan) = s.request(Request::Prepare(draft)).await? else {
        panic!("预览失败")
    };
    assert_eq!(
        plan.rows
            .iter()
            .map(|row| row.source.id.as_str())
            .collect::<Vec<_>>(),
        ["b", "c", "a"]
    );
    listing.assert_calls(1);
    Ok(())
}

#[tokio::test]
async fn search_preview_rejects_a_duplicate_on_a_later_page() -> Result<()> {
    let server = MockServer::start();
    let mut s = Session::open(&server).await?;
    let mut pages = Vec::new();
    for (cursor, next, id) in [("", "more", "a"), ("more", "", "b")] {
        pages.push(server.mock(|when, then| {
            when.path("/file/list")
                .json_body_includes(json!({"pageInfo":{"pageCursor":cursor}}).to_string());
            then.json_body(json!({"success":true,"data":{"items":[
                {"name":"x","fileId":id,"type":"file","size":2}
            ],"nextPageCursor":next}}));
        }));
    }
    let draft = Draft {
        op: Operation::Remove,
        target: String::new(),
        sources: vec![Item {
            id: "search:1:1:0".into(),
            path: "/x".into(),
            name: "x".into(),
            size: Some(2),
            ..Item::default()
        }],
    };
    assert!(
        matches!(s.request(Request::Prepare(draft)).await?,Event::Error(message) if message.contains("搜索结果"))
    );
    for page in pages {
        page.assert_calls(1);
    }
    Ok(())
}

#[tokio::test]
async fn damaged_records_report_the_cause_and_keep_shutdown_available() -> Result<()> {
    use crate::store::InvalidRecord;
    let server = MockServer::start();
    for (sql, reason) in [
        (
            "INSERT INTO jobs(account,id,priority,created) VALUES('alice','j',0,0);
          INSERT INTO items(account,job,id,ordinal,priority,step,state)
            VALUES('alice','j','i',0,0,'{}','paused')",
            InvalidRecord::TASK,
        ),
        (
            "INSERT INTO rules(account,id,version,definition,next_run)
            VALUES('alice','r',1,'malformed',0)",
            InvalidRecord::RULE,
        ),
    ] {
        let mut session = Session::open(&server).await?;
        session.backend.queue.store.write(|tx| {
            tx.execute_batch(sql)?;
            Ok(())
        })?;
        session.send(Request::Tasks(TaskQuery::default())).await?;
        let event = receive(&mut session.stream).await?.event;
        assert!(
            matches!(event, Event::Snapshot { account: Account::Invalid(ref message), .. }
            if message == reason.0),
            "{event:?}"
        );
        let event = session.request(Request::Shutdown).await?;
        assert!(matches!(event, Event::ServerStopping));
    }
    Ok(())
}
#[tokio::test]
async fn share_details_only_reach_the_requesting_session() -> Result<()> {
    use crate::protocol::share::{Action, Reply};
    let s = MockServer::start();
    let list=s.mock(|w,t|{w.path("/orchestration/personalCloud-rebuild/outlink/v1.0/getOutLinkList");t.json_body(json!({"success":true,"code":"0","data":{"result":{"resultCode":"0"},"getOutLinkLstRes":{"count":"1","outLinks":[{"linkID":"Demo","lkName":"test","url":"https://caiyun.139.com/w/i/Demo","passwd":"0abc"}]}}}));});
    let mut a = Session::open(&s).await?;
    let mut b = Session::open(&s).await?;
    let req = Request::Share {
        id: 1,
        action: Action::Detail("Demo".into()),
    };
    let r = a.request(req.clone()).await?;
    assert!(!format!("{r:?}").contains("0abc"));
    assert!(
        matches!(r,Event::Share{id:1,reply:Reply::Detail(d)} if d.code.as_deref()==Some("0abc"))
    );
    a.send(req).await?;
    for client in [&mut a, &mut b] {
        let event = client
            .request(Request::Share {
                id: 2,
                action: Action::List(1),
            })
            .await?;
        assert!(matches!(
            event,
            Event::Share {
                id: 2,
                reply: Reply::List { .. }
            }
        ));
        assert!(!serde_json::to_string(&event)?.contains("0abc"));
    }
    list.assert_calls(3);
    Ok(())
}
