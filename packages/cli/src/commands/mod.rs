mod cp;
mod delete;
mod download;
mod list;
mod login;
mod mkdir;
mod mv;
mod quota;
mod rename;
mod search;
mod sync;
mod upload;

use crate::cli::{Commands, OutputFormat};
use crate::config::paths::config_paths;
use crate::config::write::refresh_saved_token;
use crate::presentation::Present;
use crate::presentation::console::Console;
use crate::presentation::progress::transfer::Transfers;
use cloud139::auth::RefreshOptions;
use cloud139::{ClientError, Cloud139, Config, ConfigError, ConflictPolicy};
use std::path::{Path, PathBuf};

fn conflict_policy(force: bool) -> ConflictPolicy {
    if force {
        ConflictPolicy::AllowFileConflict
    } else {
        ConflictPolicy::Reject
    }
}

/// 校验配置和命令参数，再续期并执行命令。
pub(crate) async fn execute(
    command: Commands,
    config_path: Option<&Path>,
    console: Console,
    transfers: &Transfers,
) -> anyhow::Result<()> {
    // 调度任务包含各子命令的 Future，放到堆上避免占用主线程的大量栈空间。
    let result = Box::pin(dispatch(command, config_path, console.format, transfers)).await?;
    result.present(console, transfers)
}

async fn dispatch(
    command: Commands,
    config_path: Option<&Path>,
    format: OutputFormat,
    transfers: &Transfers,
) -> anyhow::Result<Box<dyn Present>> {
    if let Commands::Login(args) = command {
        return Ok(Box::new(login::execute(args, format, config_path).await?));
    }

    let paths = config_paths(config_path);
    let loaded = Config::load_from_candidates(&paths);
    if let Ok((config, _)) = &loaded {
        config.require_personal()?;
    }

    // Future 在命令参数通过前置检查后才会开始续期。
    let client = async {
        let account = Cloud139::new(prepare_config(loaded).await?)?;
        let transfers = transfers.clone();
        Ok::<_, ClientError>(account.with_progress(move |path, bytes| transfers.make(path, bytes)))
    };
    let result: Box<dyn Present> = match command {
        Commands::Quota => Box::new(quota::execute(&client.await?).await?),
        Commands::Ls(args) => {
            let options = list::preflight(&args)?;
            Box::new(list::execute(args, options, client.await?.personal()).await?)
        }
        Commands::Search(args) => {
            let options = search::preflight(&args)?;
            Box::new(search::execute(args, options, client.await?.personal()).await?)
        }
        Commands::Upload(args) => Box::new(
            transfers
                .with_display(upload::execute(args, client.await?.personal()))
                .await?,
        ),
        Commands::Download(args) => {
            download::preflight(&args)?;
            Box::new(
                transfers
                    .with_display(download::execute(args, client.await?.personal()))
                    .await?,
            )
        }
        Commands::Rm(args) => {
            delete::preflight(&args)?;
            Box::new(delete::execute(args, client.await?.personal(), format).await?)
        }
        Commands::Mkdir(args) => Box::new(mkdir::execute(args, client.await?.personal()).await?),
        Commands::Mv(args) => Box::new(mv::execute(args, client.await?.personal()).await?),
        Commands::Cp(args) => Box::new(cp::execute(args, client.await?.personal()).await?),
        Commands::Rename(args) => Box::new(rename::execute(args, client.await?.personal()).await?),
        Commands::Sync(args) => {
            let request = sync::preflight(&args)?;
            Box::new(
                sync::execute(args, request, client.await?.personal(), format, transfers).await?,
            )
        }
        Commands::Login(_) => unreachable!("登录已单独处理"),
    };
    Ok(result)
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
