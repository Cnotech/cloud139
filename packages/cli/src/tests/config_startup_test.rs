use crate::error::CommandExit;
use cloud139::{ClientError, Config, ConfigStore};

#[tokio::test]
async fn command_dispatch_uses_its_own_config_path() {
    use clap::Parser;
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("a.toml");
    let second = dir.path().join("b.toml");
    let mut config = expiring_config("account-a");
    config.storage_type = "group".into();
    ConfigStore::new(&first).overwrite(&config).unwrap();
    ConfigStore::new(&second)
        .overwrite(&expiring_config("account-b"))
        .unwrap();

    let command = || {
        crate::cli::Cli::parse_from(["cloud139", "sync", "cloud:/", "local", "--verify"]).command
    };
    let console =
        crate::presentation::console::Console::new(crate::cli::OutputFormat::Text, "sync");
    let transfers = crate::presentation::progress::transfer::Transfers::new(console, false);
    let (first, second) = tokio::join!(
        crate::commands::execute(command(), Some(&first), None, console, &transfers),
        crate::commands::execute(command(), Some(&second), None, console, &transfers),
    );
    assert!(matches!(
        first.unwrap_err().downcast_ref::<ClientError>(),
        Some(ClientError {
            detail: cloud139::ClientErrorDetail::UnsupportedStorage,
            ..
        })
    ));
    let error = second.unwrap_err();
    assert_eq!(error.downcast_ref::<CommandExit>().unwrap().code(), 2);
    assert!(matches!(
        error.root_cause().downcast_ref::<ClientError>(),
        Some(ClientError {
            detail: cloud139::ClientErrorDetail::VerifyRequiresUpload,
            ..
        })
    ));
}

fn expiring_config(account: &str) -> Config {
    {
        let mut cfg = Config::default();
        cfg.account = account.into();
        cfg.authorization = "old-authorization".into();
        cfg.refresh_token = Some("old-refresh-token".into());
        cfg.token_expire_time = Some(chrono::Utc::now().timestamp_millis() + 60_000);
        cfg
    }
}
