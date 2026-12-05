#![warn(unreachable_pub)]

mod cli;
mod commands;
mod config;
mod error;
mod log_file;
mod logger;
mod presentation;

#[cfg(test)]
mod tests;

use clap::Parser;
use cli::{Cli, OutputFormat};
use cloud139::error::ClientError;
use error::CommandExit;
use presentation::console::Console;
use presentation::transfer::Transfers;
use serde_json::json;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let console = Console::new(cli.format, cli.command.name());
    if cli.format != OutputFormat::Text {
        logger::route_status_to_stderr();
    }
    console.event("command_started", json!({}))?;
    let transfers = Transfers::new(console);
    let ticker = (cli.format == OutputFormat::Ndjson).then(|| transfers.start_ticker());
    let result = execute(cli, console, &transfers).await;
    if let Some(ticker) = ticker {
        ticker.abort();
        let _ = ticker.await;
    }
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
            if let Some(client_error) = err.downcast_ref::<ClientError>() {
                error!("{}", error::client_error_message(client_error));
            } else {
                error!("{err}");
            }
            let error_code = if err.chain().any(is_timeout) {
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

async fn execute(cli: Cli, console: Console, transfers: &Transfers) -> anyhow::Result<()> {
    if let Some(path) = &cli.log_file {
        let file = log_file::create(path, &cli)?;
        logger::init_file(file);
    }
    logger::init_verbose(&cli.verbose);
    logger::init_core_logger();
    commands::dispatch::execute(cli.command, cli.config.as_deref(), console, transfers).await
}

fn is_timeout(err: &(dyn std::error::Error + 'static)) -> bool {
    match err.downcast_ref::<ClientError>() {
        Some(ClientError::TransferStalled(_)) => true,
        Some(ClientError::Io(err)) => err.kind() == std::io::ErrorKind::TimedOut,
        Some(ClientError::Http(err)) => err.is_timeout(),
        _ => err
            .downcast_ref::<std::io::Error>()
            .is_some_and(|err| err.kind() == std::io::ErrorKind::TimedOut),
    }
}
