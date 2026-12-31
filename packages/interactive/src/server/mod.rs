mod account;
mod browse;
pub(crate) mod discovery;
mod session;
mod share;
pub(crate) mod startup;
#[cfg(test)]
mod tests;

#[cfg(feature = "offline-tui")]
pub(crate) use account::mock as mock_origin;

use crate::{
    ServerOptions,
    paths::{Guard, Paths},
    protocol::wire,
    queue::Queue,
};
use anyhow::{Context, Result, ensure};
use discovery::{Owner, Record};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, watch},
    task::JoinSet,
    time::{Instant, timeout},
};
use uuid::Uuid;

/// 已绑定监听端口并持有配置实例锁的服务。
pub struct Server {
    listener: TcpListener,
    record: Arc<Record>,
    backend: Backend,
    sessions: watch::Sender<usize>,
    _owner: Owner,
}

// 只统计完成握手的会话。连接出错、任务取消或正常退出都会释放计数。
struct ActiveSession(watch::Sender<usize>);

impl ActiveSession {
    fn new(count: watch::Sender<usize>) -> Self {
        count.send_modify(|n| *n += 1);
        Self(count)
    }
}

impl Drop for ActiveSession {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n -= 1);
    }
}

/// 触发服务正常停机的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerExit {
    HostSignal,
    ClientRequest,
}

#[derive(Clone)]
struct Backend {
    config: PathBuf,
    guard: Guard,
    queue: Queue,
    login: Arc<Semaphore>,
    shutdown: watch::Sender<bool>,
}

/// 初始化用户私有状态，绑定端口并发布连接信息。此时尚未接收客户端。
pub async fn start_server(options: ServerOptions) -> Result<Server> {
    #[cfg(target_os = "macos")]
    discovery::detach_if_requested().inspect_err(startup::failure("detach"))?;
    #[cfg(feature = "offline-tui")]
    account::mock()?;
    let paths = Paths::new(options.config.clone()).inspect_err(startup::failure("paths"))?;
    bind(options, paths).await
}

async fn bind(options: ServerOptions, paths: Paths) -> Result<Server> {
    let token = options.token.unwrap_or_else(|| Uuid::new_v4().to_string());
    ensure!(
        !token.trim().is_empty() && token.len() <= 4096 && !token.chars().any(char::is_control),
        "连接令牌无效"
    );
    let mut owner = Owner::acquire(&paths).inspect_err(startup::failure("owner"))?;
    let parent_log = std::env::var_os("CLOUD139_PARENT_LOG").map(PathBuf::from);
    let guard = paths
        .guard(options.log_path.into_iter().chain(parent_log))
        .inspect_err(startup::failure("guard"))?;
    let queue = Queue::open(&paths.instance.join("tasks.sqlite3"), guard.clone())
        .inspect_err(startup::failure("database"))?;
    let listener = TcpListener::bind(SocketAddr::new(options.bind, options.port))
        .await
        .context("监听失败，请检查地址和端口是否被占用")
        .inspect_err(startup::failure("listen"))?;
    let mut addr = listener
        .local_addr()
        .context("无法读取服务监听地址")
        .inspect_err(startup::failure("address"))?;
    if addr.ip().is_unspecified() {
        addr.set_ip(if addr.is_ipv4() {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            IpAddr::V6(Ipv6Addr::LOCALHOST)
        });
    }
    let record = Record {
        address: addr.to_string(),
        token,
        instance: Uuid::new_v4().to_string(),
        pid: std::process::id(),
    };
    owner
        .publish(&record)
        .inspect_err(startup::failure("publish"))?;
    Ok(Server {
        listener,
        record: Arc::new(record),
        sessions: watch::Sender::new(0),
        backend: Backend {
            config: paths.config,
            queue,
            guard,
            shutdown: watch::Sender::new(false),
            login: Arc::new(Semaphore::new(1)),
        },
        _owner: owner,
    })
}

fn quote(token: &str) -> String {
    if token
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && !token.starts_with('-')
    {
        return token.into();
    }
    #[cfg(windows)]
    let token = token.replace('\'', "''");
    #[cfg(not(windows))]
    let token = token.replace('\'', "'\\''");
    format!("'{token}'")
}

impl Server {
    /// 订阅本实例已通过认证的客户端会话数，初始值为零。
    pub fn subscribe_session_count(&self) -> watch::Receiver<usize> {
        self.sessions.subscribe()
    }

    /// 实际监听地址，保留通配地址和系统分配的端口。
    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// 生成可复制的连接命令，其中含有访问令牌，只允许在就绪时输出一次。
    pub fn command(&self) -> String {
        let sep = if self.record.token.starts_with('-') {
            "="
        } else {
            " "
        };
        format!(
            "cloud139 interactive --connect {} --token{sep}{}",
            self.record.address,
            quote(&self.record.token)
        )
    }
    /// 驱动账号管理、任务调度与连接处理。零会话时继续运行。
    pub async fn run(self) -> Result<()> {
        self.run_until(std::future::pending()).await
    }

    /// 收到主机信号或已认证会话的停止请求后结束会话，限时等待已派发任务收尾。
    pub async fn run_until(self, shutdown: impl Future<Output = ()>) -> Result<()> {
        self.run_until_with_reason(shutdown).await.map(|_| ())
    }

    /// 在会话和任务收尾成功后返回停机来源。
    pub async fn run_until_with_reason(
        self,
        shutdown: impl Future<Output = ()>,
    ) -> Result<ServerExit> {
        tokio::pin!(shutdown);
        // 重启后即使登录顺序相同，也不能沿用上一实例的视图与选择。
        let mut initial = account::initial();
        initial.epoch =
            (Uuid::parse_str(&self.record.instance)?.as_u128() as u64) & ((1 << 48) - 1);
        let (tx, rx) = watch::channel(initial);
        let mut worker = JoinSet::new();
        worker.spawn(account::monitor(
            self.backend.config.clone(),
            self.backend.queue.clone(),
            tx,
        ));
        let mut stopping = self.backend.shutdown.subscribe();
        let mut sessions = JoinSet::new();
        let mut window = Instant::now();
        let mut attempts = 0;
        let reason = loop {
            tokio::select! {
                _ = &mut shutdown => break ServerExit::HostSignal,
                _ = stopping.changed() => break ServerExit::ClientRequest,
                _ = worker.join_next() => anyhow::bail!("账号管理任务已意外结束"),
                _ = sessions.join_next(), if !sessions.is_empty() => {}
                accepted = self.listener.accept() => {
                    let (stream, _) = accepted?;
                    if window.elapsed() >= Duration::from_secs(1) {
                        attempts = 0;
                        window = Instant::now();
                    }
                    attempts += 1;
                    if attempts > 32 || sessions.len() >= 64 {
                        continue;
                    }
                    sessions.spawn(authenticate(
                        stream, self.record.clone(), self.backend.clone(), rx.clone(),
                        self.sessions.clone(),
                    ));
                }
            }
        };
        // 关闭身份广播使各会话进入清理流程，实例锁一直持有到任务收尾。
        self.backend.shutdown.send_replace(true);
        worker.shutdown().await;
        let close_sessions = async {
            if timeout(Duration::from_secs(2), async {
                while sessions.join_next().await.is_some() {}
            })
            .await
            .is_err()
            {
                sessions.shutdown().await;
            }
        };
        let (_, result) = tokio::join!(close_sessions, self.backend.queue.drain());
        result?;
        Ok(reason)
    }
}

async fn authenticate(
    mut stream: tokio::net::TcpStream,
    record: Arc<Record>,
    backend: Backend,
    identity: watch::Receiver<account::Identity>,
    sessions: watch::Sender<usize>,
) -> Result<()> {
    stream.set_nodelay(true)?;
    let auth = timeout(Duration::from_secs(5), wire::auth(&mut stream)).await??;
    ensure!(auth.token == record.token, "认证失败");
    if auth.version != wire::VERSION {
        let reply = wire::Handshake::Incompatible {
            supported_version: wire::VERSION,
        };
        timeout(Duration::from_secs(5), wire::send(&mut stream, &reply)).await??;
        anyhow::bail!("协议版本不兼容");
    }
    let session = Uuid::new_v4().to_string();
    let welcome = wire::Welcome {
        instance: record.instance.clone(),
        session: session.clone(),
        version: wire::VERSION,
        server_version: env!("CARGO_PKG_VERSION").parse()?,
        config_path: backend.config.display().to_string(),
        home_dir: backend
            .guard
            .home()
            .ok()
            .and_then(|p| p.into_os_string().into_string().ok()),
    };
    timeout(Duration::from_secs(5), wire::send(&mut stream, &welcome)).await??;
    let _active = ActiveSession::new(sessions);
    session::serve(stream, backend, identity, session).await
}

impl Drop for Server {
    fn drop(&mut self) {
        self.backend.queue.stop();
    }
}
