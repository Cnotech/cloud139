use crate::cli::OutputFormat;
use crate::presentation::Present;
use crate::presentation::console::Console;
use crate::presentation::operation::success;
use crate::presentation::progress::transfer::Transfers;
use serde::Serialize;

#[derive(Serialize)]
#[serde(tag = "status", rename = "saved")]
pub(crate) struct LoginOutput {
    pub(crate) config_path: String,
}

impl Present for LoginOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        if console.format != OutputFormat::Text {
            return console.result(self);
        }
        success(
            "登录成功",
            &format!("配置已保存到 {}", cloud139::display_path(&self.config_path)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::LoginOutput;

    #[test]
    fn login_result_reports_only_saved_status_and_config_path() {
        let output = LoginOutput {
            config_path: r"\\?\C:\profile.toml".into(),
        };
        assert_eq!(
            serde_json::to_value(output).unwrap(),
            serde_json::json!({"status": "saved", "config_path": r"\\?\C:\profile.toml"})
        );
    }
}
