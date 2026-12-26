use crate::error::CommandExit;
use crate::presentation::{
    Present,
    console::{Console, icon, stdout_text, try_stdout_text},
    format::frame::Frame,
    progress::transfer::Transfers,
};
use cloud139_interactive::{ClientOptions, Exit, Server, ServerExit, run_client};
use console::measure_text_width as width;
use std::io::{self, Write};
use std::net::SocketAddr;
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
                        Exit::Quit => Ok(()),
                        Exit::Interrupted => Err(CommandExit::new(130, "操作已中断").into()),
                    },
                    Self::Server(server) => serve(server).await,
                }
            })
        })
    }
}

async fn serve(server: Server) -> anyhow::Result<()> {
    let shutdown = stop_signal()?;
    let address = server.local_addr()?;
    if !address.ip().is_loopback() {
        crate::warn!(
            "交互服务监听非回环地址，令牌和数据均为明文传输。持有令牌者可按服务进程权限访问主机文件和云盘，请勿暴露到公网，建议使用 SSH 转发或加密专网"
        );
    }
    try_stdout_text(|out, columns| write_ready(out, columns, address, &server.command()))?;
    let reason = tokio::select! {
        result = server.run_until_with_reason(shutdown) => result?,
        signal = tokio::signal::ctrl_c() => {
            signal?;
            return Err(CommandExit::new(130, "服务已中断").into());
        }
    };
    if reason == ServerExit::ClientRequest {
        stdout_text(|out, columns| {
            if columns.is_some() {
                writeln!(
                    out,
                    "{}\x1b[1;32m服务端已被客户端主动关闭\x1b[0m",
                    icon("👋 ")
                )?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn write_ready(
    out: &mut dyn Write,
    columns: Option<usize>,
    address: SocketAddr,
    command: &str,
) -> io::Result<()> {
    let Some(columns) = columns else {
        return writeln!(out, "{command}");
    };
    let title = format!("\x1b[1;32m{}Cloud139 服务端已启动\x1b[0m", icon("✅ "));
    let listen = format!("{}已启动，正在监听 \x1b[1;36m{address}\x1b[0m", icon("📡 "));
    let hint = format!("\x1b[90m{}执行以下命令连接：\x1b[0m", icon("💻 "));
    let block = format!("\x1b[96;48;2;34;45;60m▎ {} \x1b[0m", highlight(command));
    let needed = width(&block).max(width(&listen)).max(width(&hint)) + 4;
    let frame = Frame::start(out, &title, columns, needed, needed)?;
    frame.row(out, &listen)?;
    frame.row(out, "")?;
    frame.row(out, &hint)?;
    // 窄屏让终端自然折行，避免边框或强调线混入复制的命令。
    frame.row(out, if needed <= columns { &block } else { command })?;
    frame.finish(out)
}

fn highlight(command: &str) -> String {
    // 令牌可能带有引号、空格或以连字符开头，保留服务端生成的完整引用。
    let Some((address, token)) = command
        .strip_prefix("cloud139 interactive --connect ")
        .and_then(|s| s.split_once(" --token"))
    else {
        return command.to_owned();
    };
    format!(
        "\x1b[1;92mcloud139\x1b[22;97m interactive \x1b[95m--connect \x1b[96m{address} \x1b[95m--token\x1b[93m{token}"
    )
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

#[cfg(test)]
mod tests {
    use super::*;
    use console::strip_ansi_codes;

    #[test]
    fn ready_frame_separates_listener_from_copyable_command() {
        let address = "[::]:12345".parse().unwrap();
        let command = "cloud139 interactive --connect [::1]:12345 --token='-示例 --token test'";
        let mut out = Vec::new();
        write_ready(&mut out, Some(120), address, command).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("48;2;"));
        let plain = strip_ansi_codes(&text);
        assert!(plain.starts_with("╭─ "));
        assert!(plain.contains("Cloud139 服务端已启动"));
        assert!(plain.contains("已启动，正在监听 [::]:12345"));
        assert!(plain.contains("执行以下命令连接："));
        assert!(plain.contains(&format!("▎ {command} ")));
        assert_eq!(plain.matches(command).count(), 1);
        let columns = width(plain.lines().next().unwrap());
        assert!(columns < 120 && plain.lines().all(|row| width(row) == columns));
    }

    #[test]
    fn ready_never_splits_long_commands_or_decorates_pipes() {
        let address = "127.0.0.1:12345".parse().unwrap();
        let command = format!(
            "cloud139 interactive --connect {address} --token {}",
            "a".repeat(4096)
        );
        let mut out = Vec::new();
        write_ready(&mut out, Some(80), address, &command).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains('╭'));
        assert_eq!(text.lines().last(), Some(command.as_str()));

        let mut pipe = Vec::new();
        write_ready(&mut pipe, None, address, &command).unwrap();
        assert_eq!(pipe, format!("{command}\n").as_bytes());
    }
}
