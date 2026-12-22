use crate::cli::{LoginArgs, LoginMethod};
use crate::error::CommandExit;
use crate::presentation::login;
use crate::presentation::operation::OperationResult;
use cloud139::auth::{self, QrLogin};
use cloud139::config::Config;
use std::future::Future;
use std::path::{Path, PathBuf};

pub(super) async fn execute(
    args: LoginArgs,
    override_path: Option<&Path>,
) -> anyhow::Result<OperationResult> {
    let path = match (args.method, args.token) {
        (None, Some(token)) => save_after_verification(override_path, auth::login(&token)).await?,
        (Some(LoginMethod::QrCode), None) => {
            let terminal = login::terminal()?;
            let session = QrLogin::start().await?;
            login::show_qr(&terminal, &session.url())?;
            save_after_verification(override_path, session.wait(login::scanned)).await?
        }
        _ => {
            return Err(
                CommandExit::new(2, "请在 login qrcode 和 login -t 中选择一种登录方式").into(),
            );
        }
    };
    Ok(OperationResult::Saved {
        config_path: path.to_string_lossy().into_owned(),
    })
}

async fn save_after_verification(
    override_path: Option<&Path>,
    verification: impl Future<Output = Result<Config, cloud139::ClientError>>,
) -> anyhow::Result<PathBuf> {
    let config = verification.await?;
    let path = crate::config::store::save_login_config(&config, override_path)?;
    crate::success!("登录成功！");
    crate::success!("配置文件已保存到: {}", path.display());
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::save_after_verification;
    use cloud139::error::ClientError;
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
            let verification = future::ready(Err(ClientError::Api(rejection.into())));
            let error = save_after_verification(Some(path), verification)
                .await
                .unwrap_err();
            assert!(matches!(error.downcast_ref::<ClientError>(),
                Some(ClientError::Api(message)) if message.message == rejection));
        }

        assert!(!missing.exists());
        assert_eq!(fs::read(existing).unwrap(), original);
    }
}
