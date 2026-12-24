use crate::cli::{InteractiveArgs, OutputFormat};
use crate::error::CommandExit;
use crate::presentation::output::interactive::InteractiveOutput;
use cloud139_interactive::{ClientOptions, ServerOptions, start_server};
use std::io::{self, IsTerminal};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;

pub(crate) fn preflight(
    args: &InteractiveArgs,
    format: OutputFormat,
    config_specified: bool,
) -> Result<(), CommandExit> {
    if format != OutputFormat::Text {
        return Err(CommandExit::new(2, "交互命令仅支持 --format text"));
    }
    if let Some(endpoint) = &args.connect {
        if config_specified {
            return Err(CommandExit::new(2, "显式连接不能使用 --config"));
        }
        if !valid_endpoint(endpoint) {
            return Err(CommandExit::new(2, "--connect 需要有效的 HOST:PORT"));
        }
    }
    if let Some(token) = &args.token {
        if token.trim().is_empty() || token.chars().any(char::is_control) {
            return Err(CommandExit::new(2, "连接令牌不能为空或包含控制字符"));
        }
        if token.len() > 4096 {
            return Err(CommandExit::new(2, "连接令牌不能超过 4096 字节"));
        }
        if !args.server && args.connect.is_none() {
            return Err(CommandExit::new(2, "--token 需要 --server 或 --connect"));
        }
    }
    if !args.server && (!io::stdin().is_terminal() || !io::stdout().is_terminal()) {
        return Err(CommandExit::new(
            2,
            "交互客户端要求标准输入和标准输出均连接终端",
        ));
    }
    Ok(())
}

fn valid_endpoint(endpoint: &str) -> bool {
    let Some((host, port)) = endpoint.rsplit_once(':') else {
        return false;
    };
    if !port.parse::<u16>().is_ok_and(|port| port != 0) {
        return false;
    }
    if let Some(ipv6) = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
    {
        return ipv6.parse::<Ipv6Addr>().is_ok();
    }
    !host.is_empty()
        && host
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-'))
}

pub(super) async fn execute(
    args: InteractiveArgs,
    config: Option<&Path>,
    log_path: Option<&Path>,
) -> anyhow::Result<InteractiveOutput> {
    let config = config.map(Path::to_path_buf);
    let log_path = log_path.map(Path::to_path_buf);
    if args.server {
        let bind = args.bind.unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        let server = start_server(ServerOptions {
            config,
            bind,
            port: args.port.unwrap_or(0),
            token: args.token,
            log_path,
        })
        .await?;
        return Ok(InteractiveOutput::Server { server, bind });
    }
    Ok(InteractiveOutput::Client(ClientOptions {
        config,
        connect: args.connect,
        token: args.token,
        log_path,
    }))
}
