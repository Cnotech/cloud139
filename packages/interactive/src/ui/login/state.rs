use super::Codes;

/// 只保存展示需要的二维码图案，不保存登录链接或凭据。
#[derive(Default)]
pub enum ScanState {
    #[default]
    Loading,
    Waiting(Codes),
    Scanned,
    Verifying,
    Failed(String),
}

impl ScanState {
    pub fn message(&self) -> &str {
        match self {
            Self::Loading => "正在获取二维码…",
            Self::Waiting(_) => "等待扫码…",
            Self::Scanned => "已扫码，请在手机上确认",
            Self::Verifying => "正在验证登录信息…",
            Self::Failed(message) => message,
        }
    }
}
