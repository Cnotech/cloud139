pub(crate) mod clean;
mod cp;
mod delete;
mod download;
pub(crate) mod interactive;
mod list;
mod login;
mod mkdir;
mod mv;
mod quota;
mod rename;
mod search;
pub(crate) mod share;
mod sync;
mod upload;

use crate::cli::{Commands, OutputFormat};
use crate::config::store_for_path;
use crate::presentation::Present;
use crate::presentation::console::Console;
use crate::presentation::progress::transfer::Transfers;
use cloud139::{ClientError, Cloud139, Config, ConfigError, ConfigStore, ConflictPolicy};
use std::path::Path;

pub(crate) fn clean_local(format: OutputFormat, custom_config: bool) -> anyhow::Result<()> {
    let result = clean::execute(format, custom_config)?;
    let console = Console::new(format, "clean");
    Box::new(result).present(console, &Transfers::idle(console))
}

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
    log_path: Option<&Path>,
    console: Console,
    transfers: &Transfers,
) -> anyhow::Result<()> {
    // 调度任务包含各子命令的 Future，放到堆上避免占用主线程的大量栈空间。
    let result = Box::pin(dispatch(
        command,
        config_path,
        log_path,
        console.format,
        transfers,
    ))
    .await?;
    result.present(console, transfers)
}

async fn dispatch(
    command: Commands,
    config_path: Option<&Path>,
    log_path: Option<&Path>,
    format: OutputFormat,
    transfers: &Transfers,
) -> anyhow::Result<Box<dyn Present>> {
    if let Commands::Login(args) = command {
        return Ok(Box::new(login::execute(args, format, config_path).await?));
    }

    if let Commands::Interactive(args) = command {
        return Ok(Box::new(
            interactive::execute(args, config_path, log_path).await?,
        ));
    }

    let store = store_for_path(config_path);
    let loaded = store.load();
    if let Ok(config) = &loaded {
        config.require_personal()?;
    }

    // Future 在命令参数通过前置检查后才会开始续期。
    let client = async {
        let config = loaded.map_err(ClientError::from)?;
        #[cfg(feature = "offline-tui")]
        let origin = cloud139_interactive::offline_origin()?;
        #[cfg(feature = "offline-tui")]
        anyhow::ensure!(
            config.personal_cloud_host.as_deref() == Some(&origin),
            "离线构建拒绝外部地址"
        );
        let config = prepare_config(
            &store,
            config,
            #[cfg(feature = "offline-tui")]
            &origin,
        )
        .await?;
        let builder = Cloud139::builder(config);
        #[cfg(feature = "offline-tui")]
        let builder = builder.test_endpoint(cloud139::TestEndpoint::loopback(&origin)?);
        let account = builder.build()?;
        let transfers = transfers.clone();
        Ok::<_, anyhow::Error>(
            account.with_progress(move |path, bytes| transfers.make(path, bytes)),
        )
    };
    let result: Box<dyn Present> = match command {
        Commands::Share(args) => share::execute(args, client, format).await?,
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
        Commands::Clean | Commands::Login(_) | Commands::Interactive(_) => {
            unreachable!("命令已单独处理")
        }
    };
    Ok(result)
}

async fn prepare_config(
    store: &ConfigStore,
    config: Config,
    #[cfg(feature = "offline-tui")] origin: &str,
) -> Result<Config, ClientError> {
    if !config.is_token_refresh_due() {
        return Ok(config);
    }

    #[cfg(feature = "offline-tui")]
    let refresh = {
        let endpoint = format!("{origin}/tellin/authTokenRefresh.do");
        let options = cloud139::auth::RefreshOptions::default().with_endpoint(&endpoint);
        store.refresh_if_due_with_options(options).await
    };
    #[cfg(not(feature = "offline-tui"))]
    let refresh = store.refresh_if_due().await;
    match refresh {
        Err(error) => match error.detail() {
            cloud139::ClientErrorDetail::UnsupportedStorage => return Err(error),
            cloud139::ClientErrorDetail::Config(ConfigError::Busy) => {
                crate::warn!("自动续期跳过（继续使用现有 Token）: 配置正在被另一个进程更新")
            }
            cloud139::ClientErrorDetail::Config(err) => crate::warn!("自动续期检查失败: {err}"),
            _ => crate::warn!("自动续期失败（继续使用现有 Token）: {error}"),
        },
        Ok(config) => return Ok(config),
    }
    let config = store.load()?;
    config.require_personal()?;
    Ok(config)
}
