use super::{cp, delete, download, list, login, mkdir, mv, rename, search, sync, upload};
use crate::cli::Commands;
use crate::config::paths::config_paths;
use crate::config::store::refresh_saved_token;
use crate::presentation::transfer::Transfers;
use crate::presentation::{console::Console, progress};
use cloud139::Cloud139;
use cloud139::auth::RefreshOptions;
use cloud139::config::Config;
use cloud139::error::{ClientError, ConfigError};
use std::path::{Path, PathBuf};

/// 校验配置和命令参数，再续期并执行命令。
pub(crate) async fn execute(
    command: Commands,
    config_path: Option<&Path>,
    console: Console,
    transfers: &Transfers,
) -> anyhow::Result<()> {
    if let Commands::Login(args) = command {
        return console.result(login::execute(args, config_path).await?);
    }

    let paths = config_paths(config_path);
    let loaded = Config::load_from_candidates(&paths);
    if let Ok((config, _)) = &loaded {
        config.require_personal()?;
    }

    let show_terminal =
        progress::terminal_enabled(console.format) && super::supports_terminal_progress(&command);
    let make_progress = progress::factory(console.format, transfers, show_terminal);
    // Future 在命令参数通过前置检查后才会开始续期。
    let client = async {
        let account = Cloud139::new(prepare_config(loaded).await?)?;
        Ok::<_, ClientError>(match make_progress {
            Some(make) => account.with_progress(make),
            None => account,
        })
    };
    let result = match command {
        Commands::Ls(args) => return list::execute(args, client.await?.personal(), console).await,
        Commands::Search(args) => {
            let options = search::preflight(&args)?;
            return search::execute(args, options, client.await?.personal(), console).await;
        }
        Commands::Upload(args) => upload::execute(args, client.await?.personal()).await?,
        Commands::Download(args) => download::execute(args, client.await?.personal()).await?,
        Commands::Rm(args) => {
            delete::preflight(&args)?;
            delete::execute(args, client.await?.personal()).await?
        }
        Commands::Mkdir(args) => mkdir::execute(args, client.await?.personal()).await?,
        Commands::Mv(args) => mv::execute(args, client.await?.personal()).await?,
        Commands::Cp(args) => cp::execute(args, client.await?.personal()).await?,
        Commands::Rename(args) => rename::execute(args, client.await?.personal()).await?,
        Commands::Sync(args) => {
            let request = sync::preflight(&args, console.format, show_terminal)?;
            return sync::execute(args, request, client.await?.personal(), console).await;
        }
        Commands::Login(_) => unreachable!("登录已单独处理"),
    };
    console.result(result)
}

async fn prepare_config(
    loaded: Result<(Config, PathBuf), ConfigError>,
) -> Result<Config, ClientError> {
    let (config, path) = loaded?;
    if !config.is_token_refresh_due() {
        return Ok(config);
    }

    match refresh_saved_token(&path, RefreshOptions::default()).await {
        Err(ClientError::UnsupportedStorage) => return Err(ClientError::UnsupportedStorage),
        Err(err) => crate::warn!("自动续期检查失败: {err}"),
        Ok(()) => {}
    }
    let config = Config::load_from_path(&path)?;
    config.require_personal()?;
    Ok(config)
}
