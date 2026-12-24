use crate::error::CommandExit;
use crate::presentation::{Present, console::Console, progress::transfer::Transfers};
use cloud139_interactive::{ClientOptions, Exit, Server, run_client};
use std::io::{self, Write};
use std::net::IpAddr;
use tokio::runtime::Handle;

pub(crate) enum InteractiveOutput {
    Client(ClientOptions),
    Server { server: Server, bind: IpAddr },
}

impl Present for InteractiveOutput {
    fn present(self: Box<Self>, _console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        if let Self::Server { server, bind } = self.as_ref() {
            if !bind.is_loopback() {
                crate::warn!(
                    "交互服务监听非回环地址，令牌和数据均为明文传输。持有令牌者可按服务进程权限访问主机文件和云盘，请勿暴露到公网，建议使用 SSH 转发或加密专网"
                );
            }
            let mut stdout = io::stdout().lock();
            writeln!(stdout, "{}", server.command())?;
            stdout.flush()?;
        }
        tokio::task::block_in_place(|| {
            Handle::current().block_on(async move {
                match *self {
                    Self::Client(options) => match run_client(options).await? {
                        Exit::Quit => Ok(()),
                        Exit::Interrupted => Err(CommandExit::new(130, "操作已中断").into()),
                    },
                    Self::Server { server, .. } => tokio::select! {
                        result = server.run() => result,
                        signal = tokio::signal::ctrl_c() => {
                            signal?;
                            Err(CommandExit::new(130, "服务已中断").into())
                        }
                    },
                }
            })
        })
    }
}
