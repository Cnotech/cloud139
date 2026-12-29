use crate::cli::{LoginArgs, LoginMethod, OutputFormat};
use crate::error::CommandExit;
use crate::presentation::output::login::LoginOutput;
use crate::presentation::prompt::login;
use cloud139::Config;
use cloud139::auth::{self, QrLogin};
use std::future::Future;
use std::path::{Path, PathBuf};

pub(super) async fn execute(
    args: LoginArgs,
    format: OutputFormat,
    override_path: Option<&Path>,
) -> anyhow::Result<LoginOutput> {
    let path = match (args.method, args.token) {
        (None, Some(token)) => {
            #[cfg(feature = "offline-tui")]
            let verification = auth::login_for_test(
                &token,
                cloud139::TestEndpoint::loopback(&cloud139_interactive::offline_origin()?)?,
            );
            #[cfg(not(feature = "offline-tui"))]
            let verification = auth::login(&token);
            save_after_verification(
                override_path,
                login::waiting(format, "正在验证 Token", verification),
            )
            .await?
        }
        (Some(LoginMethod::QrCode), None) => {
            let terminal = login::terminal()?;
            #[cfg(feature = "offline-tui")]
            let origin = cloud139_interactive::offline_origin()?;
            #[cfg(feature = "offline-tui")]
            let start = QrLogin::start_for_test(cloud139::TestEndpoint::loopback(&origin)?);
            #[cfg(not(feature = "offline-tui"))]
            let start = QrLogin::start();
            let session = login::waiting(
                format,
                cloud139_interactive::ui::login::ScanState::Loading.message(),
                start,
            )
            .await?;
            let prompt = login::QrPrompt::show(&terminal, &session.url(), format)?;
            save_after_verification(override_path, async {
                let result = session
                    .wait_with_confirmation(|| prompt.scanned(), || prompt.confirmed())
                    .await;
                drop(prompt);
                result
            })
            .await?
        }
        _ => {
            return Err(
                CommandExit::new(2, "请在 login qrcode 和 login -t 中选择一种登录方式").into(),
            );
        }
    };
    Ok(LoginOutput {
        config_path: override_path
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned(),
    })
}

async fn save_after_verification(
    override_path: Option<&Path>,
    verification: impl Future<Output = Result<Config, cloud139::ClientError>>,
) -> anyhow::Result<PathBuf> {
    let store = crate::config::store_for_path(override_path);
    let config = verification.await?;
    Ok(store.overwrite(&config)?)
}

#[cfg(test)]
mod tests {
    use super::save_after_verification;
    use cloud139::ClientError;
    use std::{fs, future};

    #[tokio::test]
    async fn rejected_login_does_not_create_or_overwrite_config() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing.toml");
        let existing = directory.path().join("existing.toml");
        let original = b"account = \"test-account\"\nauthorization = \"test-auth\"\nstorage_type = \"personal_new\"\n";
        fs::write(&existing, original).unwrap();

        let rejection = "模拟服务端拒绝凭据";
        for path in [&missing, &existing] {
            let verification = future::ready(Err(ClientError::new(
                cloud139::ClientErrorDetail::Api(rejection.into()),
            )));
            let error = save_after_verification(Some(path), verification)
                .await
                .unwrap_err();
            assert!(matches!(error.downcast_ref::<ClientError>(),
                Some(ClientError {detail:cloud139::ClientErrorDetail::Api(message), ..}) if message.message == rejection));
        }

        assert!(!missing.exists());
        assert_eq!(fs::read(existing).unwrap(), original);
    }
}
