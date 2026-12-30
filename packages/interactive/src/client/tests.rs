use super::*;
use crate::protocol::{State, Write};
use tokio::net::TcpListener;

fn welcome() -> Welcome {
    Welcome {
        version: wire::VERSION,
        server_version: env!("CARGO_PKG_VERSION").parse().unwrap(),
        instance: "test".into(),
        session: "session".into(),
        config_path: "/服务主机/账号.toml".into(),
        home_dir: Some("/home/user".into()),
    }
}

#[tokio::test]
async fn handshake_requires_current_fields_and_blocks_incompatible_protocols() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let options = ClientOptions {
        connect: Some(listener.local_addr()?.to_string()),
        token: Some("test".into()),
        config: None,
        log_path: None,
    };
    let current = serde_json::to_value(welcome())?;
    let other = wire::VERSION - 1;
    let mut incompatible = current.clone();
    incompatible["version"] = other.into();
    for key in ["server_version", "config_path"] {
        let mut incomplete = current.clone();
        incomplete.as_object_mut().unwrap().remove(key);
        assert!(serde_json::from_value::<wire::Handshake>(incomplete).is_err());
    }
    let mut invalid = current.clone();
    invalid["server_version"] = "invalid".into();
    assert!(serde_json::from_value::<wire::Handshake>(invalid).is_err());
    for (reply, accepted) in [
        (current, true),
        (incompatible, false),
        (serde_json::json!({"supported_version": other}), false),
    ] {
        let serve = async {
            let (mut peer, _) = listener.accept().await?;
            let auth = wire::auth(&mut peer).await?;
            assert_eq!(auth.version, wire::VERSION);
            wire::send(&mut peer, &reply).await
        };
        let (connected, sent) = tokio::join!(open(&options, None), serve);
        sent?;
        if accepted {
            assert_eq!(connected?.1.server_version, welcome().server_version);
        } else {
            let error = connected.err().expect("应拒绝不兼容的协议");
            assert!(error.is::<ProtocolMismatch>());
            assert!(error.to_string().contains(&format!("服务端 {other}")));
        }
    }
    Ok(())
}

fn snapshot(revision: u64, epoch: u64, account: Account) -> Update {
    Update {
        revision,
        epoch,
        event: Event::Snapshot {
            epoch,
            account,
            username: None,
            state: State {
                totals: Default::default(),
                limit: 5,
                revision,
                tasks: Vec::new(),
                rules: Vec::new(),
            },
        },
    }
}

#[tokio::test]
async fn lost_receipt_only_triggers_lookup_after_initial_snapshot() -> Result<()> {
    timeout(Duration::from_secs(5), async {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let (tx, mut events) = mpsc::channel(16);
        let (commands, mut rx) = mpsc::channel(4);
        let mut ids = BTreeSet::new();
        for round in 1..=2 {
            let client = TcpStream::connect(listener.local_addr()?).await?;
            let (mut peer, _) = listener.accept().await?;
            let welcome = welcome();
            let receive = session(client, &tx, &mut rx, false, &welcome, &mut ids);
            let drive = async {
                wire::send(
                    &mut peer,
                    &snapshot(1, 0, Account::Invalid("正在核验".into())),
                )
                .await?;
                assert!(matches!(
                    events.recv().await.transpose()?,
                    Some(Event::Connected {
                        local: false,
                        server_version: version,
                        config_path: path,
                        home_dir: Some(home),
                        ..
                    }) if path == "/服务主机/账号.toml" && home == "/home/user" && version.to_string() == env!("CARGO_PKG_VERSION")
                ));
                assert!(matches!(
                    events.recv().await.transpose()?,
                    Some(Event::Snapshot { epoch: 0, .. })
                ));
                wire::send(&mut peer, &snapshot(2, round, Account::Ready)).await?;
                assert!(matches!(
                    events.recv().await.transpose()?,
                    Some(Event::Snapshot {
                        account: Account::Ready,
                        ..
                    })
                ));
                // 重复和迟到的快照不应使页面回到未登录状态。
                wire::send(&mut peer, &snapshot(2, 0, Account::Missing)).await?;
                wire::send(&mut peer, &snapshot(1, 0, Account::Missing)).await?;
                wire::send(
                    &mut peer,
                    &Update {
                        epoch: round,
                        revision: 3,
                        event: Event::Heartbeat,
                    },
                )
                .await?;
                if round == 1 {
                    commands
                        .send(Request::Write {
                            id: "request".into(),
                            write: Write::SetLimit {
                                limit: 2,
                                revision: 2,
                            },
                        })
                        .await?;
                    let cmd: Command = wire::read(&mut peer).await?;
                    assert!(matches!(cmd.request, Request::Write { .. }));
                } else {
                    let cmd: Command = wire::read(&mut peer).await?;
                    assert_eq!(cmd.epoch, 2);
                    assert!(matches!(cmd.request,Request::Lookup(id) if id=="request"));
                    let receipt = Event::Receipt {
                        background: None,
                        accepted: true,
                        id: "request".into(),
                        message: "已接收".into(),
                    };
                    wire::send(
                        &mut peer,
                        &Update {
                            revision: 4,
                            epoch: 2,
                            event: receipt,
                        },
                    )
                    .await?;
                    assert!(matches!(events.recv().await.transpose()?, Some(Event::Receipt { .. })));
                    // 跳号后必须重新取快照，不把新内容混入已有状态。
                    wire::send(&mut peer, &snapshot(6, round, Account::Ready)).await?;
                }
                drop(peer);
                Ok::<_, anyhow::Error>(())
            };
            let (result, exercise) = tokio::join!(receive, drive);
            exercise?;
            assert!(result.is_err());
            assert!(events.try_recv().is_err());
            assert_eq!(ids.len(), if round == 1 { 1 } else { 0 });
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[tokio::test]
async fn shutdown_before_first_snapshot_waits_for_confirmation() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let stream = TcpStream::connect(listener.local_addr()?).await?;
    let (mut peer, _) = listener.accept().await?;
    let (tx, events) = mpsc::channel(8);
    let (commands, mut rx) = mpsc::channel(4);
    let link = Link { commands, events };
    let mut pending = BTreeSet::new();
    let welcome = welcome();
    let run = session(stream, &tx, &mut rx, true, &welcome, &mut pending);
    let drive = async {
        wire::send(&mut peer, &snapshot(1, 1, Account::Missing)).await?;
        let command = wire::read::<Command>(&mut peer).await?;
        assert!(matches!(command.request, Request::Shutdown));
        wire::send(
            &mut peer,
            &Update {
                epoch: 1,
                revision: 2,
                event: Event::ServerStopping,
            },
        )
        .await?;
        Ok::<_, anyhow::Error>(())
    };
    timeout(Duration::from_secs(3), async {
        tokio::try_join!(run, drive, link.shutdown())
    })
    .await??;
    Ok(())
}
