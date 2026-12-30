mod panel;

use crate::error::CommandExit;
use crate::presentation::{
    Present,
    console::{Console, icon, stdout_text, try_stdout_text},
    progress::transfer::Transfers,
};
use cloud139_interactive::{ClientOptions, Exit, Server, ServerExit, run_client};
use std::io::{self, IsTerminal};
use std::time::Duration;
use tokio::runtime::Handle;

pub(crate) enum InteractiveOutput {
    Client(ClientOptions),
    Server(Server),
}

impl Present for InteractiveOutput {
    fn present(self: Box<Self>, _console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        tokio::task::block_in_place(|| {
            Handle::current().block_on(async move {
                match *self {
                    Self::Client(options) => match run_client(options).await? {
                        Exit::Quit { available_version } => {
                            farewell("下次见！", available_version.as_deref())
                        }
                        Exit::ServerStopping => Ok(()),
                        Exit::Interrupted => Err(CommandExit::new(130, "客户端已被强制退出")
                            .with_hint("后续可按 q 优雅退出")
                            .into()),
                    },
                    Self::Server(server) => serve(server).await,
                }
            })
        })
    }
}

fn listener_warning(ip: std::net::IpAddr) -> Option<&'static str> {
    (!ip.is_loopback()).then_some(
        "交互服务监听非回环地址，令牌和数据均为明文传输。持有令牌者可按服务进程权限访问主机文件和云盘，请勿暴露到公网，建议使用 SSH 转发或加密专网",
    )
}

#[test]
fn listener_warning_only_for_non_loopback() {
    for ip in ["127.0.0.1", "127.0.0.2", "::1"] {
        assert!(listener_warning(ip.parse().unwrap()).is_none());
    }
    for ip in ["0.0.0.0", "10.0.0.1", "::", "fd00::1"] {
        let message = listener_warning(ip.parse().unwrap()).unwrap();
        assert!(message.contains("明文传输") && message.contains("请勿暴露到公网"));
    }
}

async fn serve(server: Server) -> anyhow::Result<()> {
    let shutdown = stop_signal()?;
    let address = server.local_addr()?;
    if let Some(warning) = listener_warning(address.ip()) {
        crate::warn!("{warning}");
    }
    let command = server.command();
    let mut sessions = server.subscribe_session_count();
    let mut panel = if io::stdout().is_terminal() {
        panel::Panel::start(address, &command)?
    } else {
        try_stdout_text(|out, _| writeln!(out, "{command}"))?;
        None
    };
    let running = server.run_until_with_reason(shutdown);
    tokio::pin!(running);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    let mut resize = tokio::time::interval(Duration::from_millis(300));
    resize.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let reason = loop {
        tokio::select! {
            result = &mut running => break result?,
            signal = &mut interrupt => {
                signal?;
                return Err(CommandExit::new(130, "服务已中断").into());
            }
            changed = sessions.changed(), if panel.is_some() => {
                if changed.is_err() { break running.await?; }
            }
            _ = resize.tick(), if panel.is_some() => {}
        }
        if let Some(display) = &mut panel {
            // 绘制终端时不持有会话计数的读锁。显示故障不应中断服务。
            let count = *sessions.borrow_and_update();
            if display.update(count).is_err() {
                panel = None;
                crate::warn!("终端不可用，已停止刷新会话数，服务仍在运行");
            }
        }
    };
    if let Some(display) = &mut panel {
        let _ = display.update(0);
    }
    drop(panel);
    if reason == ServerExit::ClientRequest {
        farewell("服务端已被客户端主动关闭", None)?;
    }
    Ok(())
}

fn farewell(message: &str, available_version: Option<&str>) -> anyhow::Result<()> {
    stdout_text(|out, columns| {
        if columns.is_some() {
            write!(out, "{}\x1b[1;32m{message}\x1b[0m", icon("👋 "))?;
            if let Some(version) = available_version {
                write!(
                    out,
                    " \x1b[33m别忘了更新到 \x1b[1m{version}\x1b[22m 哦～\x1b[0m"
                )?;
            }
            writeln!(out)?;
        }
        Ok(())
    })?;
    Ok(())
}

// 主机侧的正常停机信号。Ctrl+C 仍可随时中断等待。
#[cfg(unix)]
fn stop_signal() -> io::Result<impl Future<Output = ()>> {
    let mut signal = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    Ok(async move {
        signal.recv().await;
    })
}

#[cfg(windows)]
fn stop_signal() -> io::Result<impl Future<Output = ()>> {
    let mut signal = tokio::signal::windows::ctrl_break()?;
    Ok(async move {
        signal.recv().await;
    })
}

#[cfg(not(any(unix, windows)))]
fn stop_signal() -> io::Result<impl Future<Output = ()>> {
    Ok(std::future::pending())
}
