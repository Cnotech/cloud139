use super::*;
use crate::protocol::{
    Account, Event, Request, View, Write,
    wire::{Authenticate, Command, Update, Welcome},
};
use cloud139::{Cloud139, Config};
use httpmock::prelude::*;
use serde_json::json;
use tokio::{net::TcpStream, sync::mpsc};

fn options() -> ServerOptions {
    ServerOptions {
        config: None,
        bind: Ipv4Addr::LOCALHOST.into(),
        port: 0,
        token: None,
        log_path: None,
    }
}

fn paths(dir: &std::path::Path) -> Paths {
    Paths {
        config: dir.join("config.toml"),
        instance: dir.join("instances/test"),
    }
}

async fn receive(stream: &mut TcpStream) -> Result<Update> {
    timeout(Duration::from_secs(5), wire::read(stream)).await?
}

#[tokio::test]
async fn authentication_excludes_untrusted_requests_and_rotates_on_restart() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let layout = paths(tmp.path());
    std::fs::create_dir_all(&layout.instance)?;
    let server = bind(options(), layout).await?;
    let record = server.record.clone();
    assert!(server.command().contains(&record.address));
    assert!(bind(options(), paths(tmp.path())).await.is_err());
    let mut count = server.subscribe_session_count();
    assert_eq!(*count.borrow(), 0);
    let handle = tokio::spawn(server.run());
    for (version, token) in [
        (wire::VERSION, "wrong"),
        (wire::VERSION + 1, "wrong"),
        (wire::VERSION - 1, &*record.token),
        (wire::VERSION + 1, &*record.token),
    ] {
        let mut stream = TcpStream::connect(&record.address).await?;
        wire::send(
            &mut stream,
            &Authenticate {
                version,
                token: token.into(),
            },
        )
        .await?;
        let reply = timeout(
            Duration::from_secs(2),
            wire::read::<wire::Handshake>(&mut stream),
        )
        .await?;
        if token == record.token {
            assert!(matches!(
                reply?,
                wire::Handshake::Incompatible {
                    supported_version: wire::VERSION
                }
            ));
        } else {
            assert!(reply.is_err());
        }
    }
    let mut unauth = TcpStream::connect(&record.address).await?;
    wire::send(
        &mut unauth,
        &Command {
            epoch: 1,
            request: Request::Login { id: 1, token: None },
        },
    )
    .await?;
    assert!(receive(&mut unauth).await.is_err());
    assert!(!count.has_changed()?);
    let mut clients = Vec::new();
    for _ in 0..2 {
        let mut stream = TcpStream::connect(&record.address).await?;
        wire::send(
            &mut stream,
            &Authenticate {
                version: wire::VERSION,
                token: record.token.clone(),
            },
        )
        .await?;
        let welcome: Welcome = wire::read(&mut stream).await?;
        assert_eq!(
            welcome.server_version.to_string(),
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(welcome.instance, record.instance);
        let mut snapshot = receive(&mut stream).await?;
        if matches!(
            snapshot.event,
            Event::Snapshot {
                account: Account::Invalid(_),
                ..
            }
        ) {
            snapshot = receive(&mut stream).await?;
        }
        assert!(matches!(
            snapshot.event,
            Event::Snapshot {
                account: Account::Missing,
                ..
            }
        ));
        clients.push(stream);
        assert_eq!(*count.borrow(), clients.len());
    }
    while clients.pop().is_some() {
        timeout(
            Duration::from_secs(3),
            count.wait_for(|n| *n == clients.len()),
        )
        .await??;
    }
    assert!(!tmp.path().join("config.toml").exists());
    handle.abort();
    let _ = handle.await;
    let server = bind(options(), paths(tmp.path())).await?;
    assert_ne!(server.record.instance, record.instance);
    assert_ne!(server.record.token, record.token);
    let address = server.record.address.clone();
    let handle = tokio::spawn(server.run());
    let mut stale = TcpStream::connect(&address).await?;
    wire::send(
        &mut stale,
        &Authenticate {
            version: wire::VERSION,
            token: record.token.clone(),
        },
    )
    .await?;
    assert!(
        timeout(Duration::from_secs(2), wire::read::<Welcome>(&mut stale))
            .await?
            .is_err()
    );
    let mut silent = TcpStream::connect(&address).await?;
    assert!(
        timeout(Duration::from_secs(8), wire::read::<Welcome>(&mut silent))
            .await?
            .is_err()
    );
    handle.abort();
    let _ = handle.await;
    Ok(())
}

#[tokio::test]
async fn invalid_config_rejects_login_without_touching_file() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let layout = paths(tmp.path());
    std::fs::create_dir_all(&layout.instance)?;
    std::fs::write(&layout.config, b"[bad")?;
    let server = bind(options(), layout).await?;
    let record = server.record.clone();
    let handle = tokio::spawn(server.run());
    let mut stream = TcpStream::connect(&record.address).await?;
    wire::send(
        &mut stream,
        &Authenticate {
            version: wire::VERSION,
            token: record.token.clone(),
        },
    )
    .await?;
    let _: Welcome = wire::read(&mut stream).await?;
    let epoch = loop {
        let state = receive(&mut stream).await?;
        if let Event::Snapshot {
            account: Account::Invalid(message),
            ..
        } = state.event
            && message.contains("修复")
        {
            break state.epoch;
        }
    };
    wire::send(
        &mut stream,
        &Command {
            epoch,
            request: Request::Login { id: 7, token: None },
        },
    )
    .await?;
    assert!(matches!(
        receive(&mut stream).await?.event,
        Event::Login {
            id: 7,
            status: crate::protocol::LoginStatus::Failed(_)
        }
    ));
    assert_eq!(std::fs::read(tmp.path().join("config.toml"))?, b"[bad");
    handle.abort();
    let _ = handle.await;
    Ok(())
}

fn cloud(mock: &MockServer) -> Result<Cloud139> {
    let mut config = Config::default();
    config.account = "虚构账号".into();
    config.authorization = "fake".into();
    config.personal_cloud_host = Some(mock.base_url());
    Ok(Cloud139::builder(config)
        .test_endpoint(cloud139::TestEndpoint::loopback(&mock.base_url())?)
        .build()?)
}

#[tokio::test]
async fn cursor_retries_failed_page_and_replays_only_cached_response() -> Result<()> {
    let mock = MockServer::start();
    let page = |from: usize, n: usize, next: &str| json!({"success":true,"data":{"items":(from..from+n).map(|i|json!({"name":format!("报告-{i:03}"),"fileId":format!("id-{i}"),"type":"folder"})).collect::<Vec<_>>(),"nextPageCursor":next}});
    let first = mock.mock(|when, then| {
        when.path("/file/list")
            .json_body_includes(r#"{"pageInfo":{"pageCursor":""}}"#);
        then.json_body(page(1, 100, "c2"));
    });
    let mut failure = mock.mock(|when, then| {
        when.path("/file/list")
            .json_body_includes(r#"{"pageInfo":{"pageCursor":"c2"}}"#);
        then.json_body(
            json!({"success":true,"data":{"items":[{"fileId":"bad"}],"nextPageCursor":"wrong"}}),
        );
    });
    let third = mock.mock(|when, then| {
        when.path("/file/list")
            .json_body_includes(r#"{"pageInfo":{"pageCursor":"c3"}}"#);
        then.json_body(page(201, 30, ""));
    });
    let (send, pages) = mpsc::channel(4);
    let (tx, mut events) = mpsc::channel(4);
    let worker = tokio::spawn(browse::serve(
        1,
        View::Directory("/".into()),
        browse::Directory::default(),
        cloud(&mock)?,
        Guard::new(vec![])?,
        pages,
        tx,
    ));
    for _ in 0..2 {
        send.send(browse::PageRequest {
            page: 1,
            local_filter: None,
        })
        .await?;
        assert!(
            matches!(events.recv().await,Some(Event::Page{page:1,items,more:true,..}) if items.len()==100)
        );
    }
    first.assert_calls(1);
    failure.assert_calls(0);
    send.send(browse::PageRequest {
        page: 2,
        local_filter: None,
    })
    .await?;
    assert!(matches!(events.recv().await, Some(Event::PageError { .. })));
    failure.assert_calls(1);
    failure.delete();
    let second = mock.mock(|when, then| {
        when.path("/file/list")
            .json_body_includes(r#"{"pageInfo":{"pageCursor":"c2"}}"#);
        then.json_body(page(101, 100, "c3"));
    });
    for (page, n) in [(2, 100), (2, 100), (3, 30)] {
        send.send(browse::PageRequest {
            page,
            local_filter: None,
        })
        .await?;
        let event = events.recv().await;
        assert!(
            matches!(event,Some(Event::Page{page:p,items,more,..}) if p==page && items.len()==n && more==(page<3))
        );
    }
    second.assert_calls(1);
    third.assert_calls(1);
    drop(send);
    worker.await?;
    Ok(())
}

#[tokio::test]
async fn two_sessions_share_settings_and_refuse_old_account_writes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mock = MockServer::start();
    let guard = Guard::new(vec![])?;
    let queue = Queue::open(&dir.path().join("db"), guard.clone())?;
    let backend = Backend {
        guard,
        queue: queue.clone(),
        config: dir.path().join("missing"),
        shutdown: watch::Sender::new(false),
        login: Arc::new(Semaphore::new(1)),
    };
    let mut user = account::Identity {
        epoch: 1,
        status: Account::Ready,
        cloud: Some(cloud(&mock)?),
        key: "alice".into(),
        quota: Default::default(),
    };
    let (tx, rx) = watch::channel(user.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let mut clients = Vec::new();
    let mut workers = JoinSet::new();
    for session_id in ["a", "b"] {
        let mut client = TcpStream::connect(listener.local_addr()?).await?;
        let (stream, _) = listener.accept().await?;
        workers.spawn(session::serve(
            stream,
            backend.clone(),
            rx.clone(),
            session_id.into(),
        ));
        let state = receive(&mut client).await?;
        assert!(matches!(state.event,Event::Snapshot{state,..} if state.limit==5));
        clients.push(client);
    }
    for limit in [16, 1] {
        let id = format!("limit-{limit}");
        let revision = queue.state_for_test("alice")?.revision;
        let command = Command {
            epoch: 1,
            request: Request::Write {
                id: id.clone(),
                write: Write::SetLimit { limit, revision },
            },
        };
        wire::send(&mut clients[0], &command).await?;
        for client in &mut clients {
            loop {
                if let Event::Snapshot { state, .. } = receive(client).await?.event {
                    assert_eq!(state.limit, limit);
                    break;
                }
            }
        }
        assert!(queue.lookup("alice", &id).is_ok());
        assert!(queue.lookup("bob", &id).is_err());
    }
    user.epoch = 2;
    user.key = "bob".into();
    tx.send_replace(user);
    let client = &mut clients[1];
    assert_eq!(receive(client).await?.epoch, 2);
    wire::send(
        client,
        &Command {
            epoch: 1,
            request: Request::Write {
                id: "old".into(),
                write: Write::SetLimit {
                    limit: 10,
                    revision: queue.state_for_test("bob")?.revision,
                },
            },
        },
    )
    .await?;
    assert!(matches!(receive(client).await?.event, Event::Error(_)));
    assert_eq!(queue.state_for_test("bob")?.limit, 1);
    assert!(queue.lookup("bob", "old").is_err());
    Ok(())
}

#[tokio::test]
async fn quit_only_closes_one_session_and_shutdown_releases_instance() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let layout = paths(temp.path());
    std::fs::create_dir_all(&layout.instance)?;
    let server = bind(options(), layout).await?;
    let record = server.record.clone();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let handle = tokio::spawn(server.run_until_with_reason(async {
        let _ = stopped.await;
    }));
    let connect = || {
        crate::client::connect(crate::ClientOptions {
            log_path: None,
            config: None,
            connect: Some(record.address.clone()),
            token: Some(record.token.clone()),
        })
    };
    for _ in 0..2 {
        let mut link = connect();
        timeout(Duration::from_secs(3), async {
            while let Some(event) = link.recv().await.unwrap() {
                if matches!(
                    event,
                    Event::Snapshot {
                        account: Account::Missing,
                        ..
                    }
                ) {
                    return;
                }
            }
            panic!("服务意外断开");
        })
        .await?;
        timeout(Duration::from_millis(900), link.close()).await?;
        assert!(!handle.is_finished());
    }
    stop.send(()).unwrap();
    assert_eq!(
        timeout(Duration::from_secs(3), handle).await???,
        ServerExit::HostSignal
    );
    assert!(!paths(temp.path()).instance.join("discovery.json").exists());
    let restarted = bind(options(), paths(temp.path())).await?;
    assert_ne!(restarted.record.instance, record.instance);
    Ok(())
}

mod sessions;

// 默认的单线程 Tokio 测试运行时内，每个用例独占回环端点，避免修改进程环境。
thread_local! {
    static ORIGIN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn mock_origin_for_test() -> Result<String> {
    ORIGIN
        .with_borrow(Clone::clone)
        .context("未设置本机模拟服务")
}

struct LocalOrigin;

impl LocalOrigin {
    fn new(mock: &MockServer) -> Self {
        assert!(ORIGIN.replace(Some(mock.base_url())).is_none());
        Self
    }
}

impl Drop for LocalOrigin {
    fn drop(&mut self) {
        ORIGIN.take();
    }
}

mod identity;
