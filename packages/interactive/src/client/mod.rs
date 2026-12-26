#[cfg(test)]
mod tests;

use crate::{
    ClientOptions,
    paths::Paths,
    protocol::{
        Account, Event, ReloginStatus, Request,
        wire::{self, Authenticate, Command, Update, Welcome},
    },
    server::discovery,
};
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeSet;
use tokio::{
    io::AsyncWriteExt,
    net::TcpStream,
    sync::mpsc,
    time::{Duration, sleep, timeout},
};

pub(crate) struct Link {
    pub commands: mpsc::Sender<Request>,
    pub events: mpsc::Receiver<Event>,
}

#[derive(Debug)]
struct ProtocolMismatch(u16);

impl std::fmt::Display for ProtocolMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "协议版本不兼容（客户端 {}，服务端 {}），请升级较旧的一端并重启",
            wire::VERSION,
            self.0
        )
    }
}

impl Link {
    /// 只在当前连接发送一次停止请求。失联后不能把它重放到新实例。
    pub async fn shutdown(mut self) -> Result<()> {
        timeout(Duration::from_secs(8), async {
            self.commands
                .send(Request::Shutdown)
                .await
                .context("服务连接已关闭")?;
            while let Some(event) = self.events.recv().await {
                match event {
                    Event::ServerStopping => return Ok(()),
                    Event::Fatal(message) => bail!("{message}"),
                    Event::Disconnected(_) => break,
                    _ => {}
                }
            }
            bail!("连接已断开，无法确认服务是否停止")
        })
        .await
        .context("等待服务确认停止超时")?
    }

    /// 发完已排队的命令后半关闭连接。对端若无响应，也不能阻塞用户退出。
    pub async fn close(mut self) {
        drop(self.commands);
        let _ = timeout(Duration::from_secs(1), async {
            while self.events.recv().await.is_some() {}
        })
        .await;
    }
}

pub(crate) fn connect(options: ClientOptions) -> Link {
    let (commands, rx) = mpsc::channel(32);
    let (tx, events) = mpsc::channel(64);
    tokio::spawn(async move {
        tokio::select! {
            _=tx.closed()=>{},
            result=run(options,rx,&tx)=>if let Err(e)=result { let _=tx.send(Event::Fatal(e.to_string())).await; },
        }
    });
    Link { commands, events }
}

async fn run(
    options: ClientOptions,
    mut rx: mpsc::Receiver<Request>,
    tx: &mpsc::Sender<Event>,
) -> Result<()> {
    // 显式连接绝不访问账号文件，也不根据 IP 猜测路径归属。
    let paths = if options.connect.is_some() {
        None
    } else {
        Some(Paths::new(options.config.clone())?)
    };
    let mut first = true;
    let mut pending = BTreeSet::new();
    loop {
        let result = timeout(Duration::from_secs(15), open(&options, paths.as_ref())).await;
        match result {
            Ok(Ok((stream, welcome))) => {
                // 首次连接前可能已经按 q。重连时则丢弃旧连接遗留的请求。
                if !first {
                    while let Ok(request) = rx.try_recv() {
                        if let Request::Write { id, .. } = request {
                            pending.insert(id);
                        }
                    }
                }
                first = false;
                let result =
                    session(stream, tx, &mut rx, paths.is_some(), &welcome, &mut pending).await;
                if result.is_ok() || rx.is_closed() {
                    return Ok(());
                }
                tx.send(Event::Disconnected("连接已断开，正在重新连接…".into()))
                    .await?;
            }
            Ok(Err(e)) if first || e.is::<ProtocolMismatch>() => return Err(e),
            Err(_) if first => bail!("连接超时，请检查服务地址与端口"),
            _ => {
                tx.send(Event::Disconnected(
                    "重连失败，正在重试，请检查服务或最新连接命令".into(),
                ))
                .await?;
            }
        }
        sleep(Duration::from_secs(2)).await;
    }
}

async fn open(options: &ClientOptions, paths: Option<&Paths>) -> Result<(TcpStream, Welcome)> {
    let (address, token, instance) = if let Some(paths) = paths {
        let rec = discovery::automatic(paths, options.log_path.as_deref()).await?;
        (rec.address, rec.token, Some(rec.instance))
    } else {
        (
            options.connect.clone().context("缺少服务地址")?,
            options.token.clone().context("缺少连接令牌")?,
            None,
        )
    };
    let mut stream = TcpStream::connect(&address)
        .await
        .context("无法连接后台服务，请检查地址和端口")?;
    stream.set_nodelay(true)?;
    wire::send(
        &mut stream,
        &Authenticate {
            version: wire::VERSION,
            token,
        },
    )
    .await
    .context("发送认证请求失败")?;
    let reply = wire::read::<wire::Handshake>(&mut stream)
        .await
        .map_err(|_| anyhow::anyhow!("认证失败，请核对最新连接命令及双方协议版本"))?;
    let mut welcome = match reply {
        wire::Handshake::Incompatible { supported_version } => {
            bail!(ProtocolMismatch(supported_version))
        }
        wire::Handshake::Welcome(welcome) => welcome,
    };
    if welcome.version != wire::VERSION {
        bail!(ProtocolMismatch(welcome.version));
    }
    ensure!(
        instance.is_none_or(|id| id == welcome.instance),
        "服务实例已变化，请重试"
    );
    // 旧服务未返回路径时，仅自动连接能从已核对实例的本机配置确定路径。
    if welcome.config_path.is_none() {
        welcome.config_path = paths.map(|paths| paths.config.display().to_string());
    }
    Ok((stream, welcome))
}

async fn session(
    stream: TcpStream,
    tx: &mpsc::Sender<Event>,
    rx: &mut mpsc::Receiver<Request>,
    local: bool,
    welcome: &Welcome,
    pending: &mut BTreeSet<String>,
) -> Result<()> {
    let capabilities = &welcome.capabilities;
    let direct_rename = capabilities.iter().any(|c| c == wire::DIRECT_RENAME);
    let supports_shutdown = capabilities.iter().any(|c| c == wire::SHUTDOWN);
    let supports_relogin = capabilities.iter().any(|c| c == wire::RELOGIN);
    let supports_login = capabilities.iter().any(|c| c == wire::LOGIN);
    let mut ready = false;
    let mut legacy_scan = None;
    let mut deferred = None;
    let peer = stream.peer_addr()?.to_string();
    let (mut reader, mut writer) = stream.into_split();
    let mut epoch = None;
    let mut revision = 0;
    let mut recovering = true;
    'connected: loop {
        // 保留同一个读取 future，发送请求时不能丢弃已读到的半帧。
        // TCP 半开连接不会立即返回 EOF。连续缺失心跳时禁写，走重新认证和回执查询。
        let reading = timeout(Duration::from_secs(20), wire::read::<Update>(&mut reader));
        tokio::pin!(reading);
        let update = loop {
            tokio::select! {
                result = &mut reading => break result??,
                request = async {
                    match deferred.take() {
                        Some(request) => Some(request),
                        None => rx.recv().await,
                    }
                }, if epoch.is_some() => {
                    let Some(request) = request else {break 'connected};
                    // 旧服务只支持首次扫码，登录后才能使用带请求号的重新登录。
                    let request = match request {
                        Request::Login { id, token } if !supports_login => {
                            if ready && supports_relogin {
                                Request::Relogin { id, token }
                            } else if !ready && token.is_none() {
                                legacy_scan = Some(id);
                                Request::LoginStart
                            } else {
                                tx.send(Event::Relogin {
                                    id, status: ReloginStatus::Failed("请升级并重启服务端后重试".into()),
                                }).await?;
                                continue;
                            }
                        }
                        Request::LoginCancel => {
                            legacy_scan = None;
                            Request::LoginCancel
                        }
                        other => other,
                    };
                    if matches!(request, Request::Shutdown) && !supports_shutdown {
                        tx.send(Event::Fatal("当前服务版本不支持退出服务端，请升级并重启服务".into())).await?;
                        return Ok(());
                    }
                    if let Request::Write {id,..} = &request {
                        pending.insert(id.clone());
                    }
                    let command = Command {epoch:epoch.unwrap(), request};
                    timeout(Duration::from_secs(10),wire::send(&mut writer,&command)).await??;
                }
            }
        };
        if update.revision <= revision {
            continue;
        }
        ensure!(update.revision == revision + 1, "事件序号不连续");
        revision = update.revision;
        if matches!(update.event, Event::ServerStopping) {
            tx.send(Event::ServerStopping).await?;
            return Ok(());
        }
        if matches!(update.event, Event::Heartbeat) {
            continue;
        }
        if let Event::Snapshot {
            epoch: next,
            account,
            ..
        } = &update.event
        {
            ensure!(*next == update.epoch, "快照代次无效");
            ready = *account == Account::Ready;
            if epoch != Some(*next) {
                legacy_scan = None;
            }
            if epoch.is_none() {
                tx.send(Event::Connected {
                    peer: peer.clone(),
                    server_version: welcome.server_version.clone(),
                    config_path: welcome.config_path.clone(),
                    home_dir: welcome.home_dir.clone(),
                    local,
                    direct_rename,
                    directory_order: capabilities.iter().any(|c| c == wire::DIRECTORY_ORDER),
                })
                .await?;
            }
            if epoch.is_some() && epoch != Some(*next) {
                // 账号切换丢弃旧账号的请求，停服只与当前认证连接有关。
                while let Ok(request) = rx.try_recv() {
                    if matches!(request, Request::Shutdown) {
                        deferred = Some(request);
                    }
                }
            }
            epoch = Some(*next);
            if recovering && *account == Account::Ready {
                recovering = false;
                for id in pending.iter() {
                    let command = Command {
                        epoch: *next,
                        request: Request::Lookup(id.clone()),
                    };
                    timeout(Duration::from_secs(10), wire::send(&mut writer, &command)).await??;
                }
            }
        }
        if Some(update.epoch) == epoch {
            if let Event::Receipt { id, .. } = &update.event {
                pending.remove(id);
            }
            let event = match update.event {
                Event::Login { url, message } => {
                    let Some(id) = legacy_scan else { continue };
                    let status = match url {
                        Some(_) if message.starts_with("已扫码") => ReloginStatus::Scanned,
                        Some(url) => ReloginStatus::Qr(url),
                        None if message.starts_with("已登录") => {
                            ReloginStatus::Saved { changed: true }
                        }
                        None => ReloginStatus::Failed(message),
                    };
                    Event::Relogin { id, status }
                }
                other => other,
            };
            tx.send(event).await?;
        }
    }
    // 让服务端读到 EOF，等它释放本会话的读取任务并关闭写端。
    writer.shutdown().await?;
    tokio::io::copy(&mut reader, &mut tokio::io::sink()).await?;
    Ok(())
}
