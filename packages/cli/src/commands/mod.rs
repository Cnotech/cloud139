mod cp;
mod delete;
pub(crate) mod dispatch;
mod download;
mod list;
mod login;
mod mkdir;
mod mv;
mod rename;
mod search;
mod sync;
mod upload;

use crate::cli::Commands;

fn supports_terminal_progress(command: &Commands) -> bool {
    match command {
        Commands::Sync(_) => true,
        Commands::Upload(args) => upload::supports_terminal_progress(args),
        _ => false,
    }
}
