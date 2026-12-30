#![warn(unreachable_pub)]

mod cli;
mod commands;
mod config;
mod error;
mod logger;
mod presentation;

use clap::{Parser, error::ErrorKind};
use cli::{Cli, Commands};
use cloud139::ClientError;
use error::CommandExit;
use presentation::console::Console;
use presentation::progress::transfer::Transfers;
use serde_json::json;

fn main() -> anyhow::Result<()> {
    let cli = parse_cli();
    // 恢复入口必须早于运行时、文件日志、配置和进度初始化。
    if matches!(cli.command, Commands::Clean) {
        logger::startup(&cli);
        if let Err(error) = commands::clean_local(cli.format, cli.config.is_some()) {
            eprintln!("{}", presentation::console::visible(&format!("{error:#}")));
            std::process::exit(
                error
                    .downcast_ref::<CommandExit>()
                    .map_or(1, CommandExit::code),
            );
        }
        return Ok(());
    }
    run(cli)
}

#[tokio::main]
async fn run(cli: Cli) -> anyhow::Result<()> {
    if let Commands::Interactive(args) = &cli.command
        && let Err(error) = commands::interactive::preflight(args, cli.format, cli.config.is_some())
    {
        logger::startup(&cli);
        presentation::error::report(&error.into(), None);
        logger::hint("示例 cloud139 interactive --connect 127.0.0.1:12345 --token TOKEN");
        std::process::exit(2);
    }
    logger::set_format(cli.format);
    let config_path = cli.config.clone();
    let console = Console::new(cli.format, cli.command.name());
    console.event("command_started", json!({}))?;
    let upload = match &cli.command {
        Commands::Upload(_) => true,
        Commands::Sync(args) => args.dest.starts_with("cloud:"),
        _ => false,
    };
    let transfers = Transfers::new(console, upload);
    // 校验同步要在逐个比对内容后才知道哪些文件需要传输。
    let report_percent = !matches!(&cli.command, Commands::Sync(args) if args.verify);
    let ticker = if matches!(cli.command, Commands::Interactive(_)) {
        None
    } else {
        transfers.start_ticker(report_percent)
    };
    let share_command = matches!(cli.command, Commands::Share(_));
    let use_progress_interrupt = share_command
        || !matches!(cli.command, Commands::Interactive(_)) && transfers.has_terminal_progress();
    let result = tokio::select! {
        result = execute(cli, console, &transfers) => result,
        Ok(()) = tokio::signal::ctrl_c(), if use_progress_interrupt => {
            Err(CommandExit::new(130, "操作已中断").into())
        }
    };
    if let Some(ticker) = ticker {
        ticker.abort();
        let _ = ticker.await;
    }
    transfers.finish_progress(result.is_ok());
    let exit_code = match result {
        Ok(()) => {
            console.event("command_finished", json!({"exit_code": 0}))?;
            0
        }
        Err(err) => {
            let code = err
                .downcast_ref::<CommandExit>()
                .map_or(1, CommandExit::code);
            debug!("命令执行失败 exit_code={code}");
            presentation::error::report(&err, config_path.as_deref());
            let error_code = if let Some(reason) = err
                .downcast_ref::<ClientError>()
                .and_then(cloud139::share::ShareError::from_error)
            {
                reason.code()
            } else if let Some(partial) = err.downcast_ref::<commands::share::cancel::Partial>() {
                partial.0
            } else if err.chain().any(is_timeout) {
                "timeout"
            } else if code == 2 {
                "invalid_arguments"
            } else {
                "command_failed"
            };
            console.event(
                "command_finished",
                json!({"exit_code": code, "error_code": error_code}),
            )?;
            code
        }
    };
    logger::flush_file();
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
    Ok(())
}

fn parse_cli() -> Cli {
    let mut args: Vec<_> = std::env::args_os().collect();
    if args.len() == 1 {
        args.push("interactive".into());
    }
    let share = args
        .iter()
        .skip(1)
        .any(|a| a == "share" || a.to_string_lossy().starts_with("--code"));
    let sensitive = share
        || args.iter().skip(1).any(|arg| {
            let arg = arg.to_string_lossy();
            matches!(
                arg.as_ref(),
                "interactive" | "login" | "--server" | "--connect"
            ) || arg.starts_with("--token")
                || arg.starts_with("-t")
        });
    match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error)
            if sensitive
                && !matches!(
                    error.kind(),
                    ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
                ) =>
        {
            let reason = match error.kind() {
                ErrorKind::ArgumentConflict => "参数组合冲突",
                ErrorKind::MissingRequiredArgument => "缺少必需参数",
                ErrorKind::InvalidValue | ErrorKind::ValueValidation => "参数值无效",
                _ => "无法解析命令参数",
            };
            crate::error!("{reason}");
            crate::logger::hint(if share {
                "查看 cloud139 share --help"
            } else {
                "查看 cloud139 interactive --help 或 cloud139 login --help"
            });
            std::process::exit(2);
        }
        Err(error) => error.exit(),
    }
}

async fn execute(cli: Cli, console: Console, transfers: &Transfers) -> anyhow::Result<()> {
    let log_path = logger::init(&cli)?;
    commands::execute(
        cli.command,
        cli.config.as_deref(),
        log_path.as_deref(),
        console,
        transfers,
    )
    .await
}

fn is_timeout(err: &(dyn std::error::Error + 'static)) -> bool {
    match err.downcast_ref::<ClientError>() {
        Some(error) => error.is_timeout(),
        _ => err
            .downcast_ref::<std::io::Error>()
            .is_some_and(|err| err.kind() == std::io::ErrorKind::TimedOut),
    }
}

#[cfg(test)]
mod tests;
