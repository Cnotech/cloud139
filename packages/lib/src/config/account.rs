use super::{TOKEN_REFRESH_THRESHOLD_MS, personal::PERSONAL_STORAGE_TYPE};
use serde::{Deserialize, Serialize};
use std::fmt;

/// 个人云账号凭据和文件操作选项。
///
/// 默认配置使用 `personal_new` 存储类型。调用云端接口前，需提供有效的账号和凭据。
/// `Debug` 仅显示诊断字段及凭据是否已配置。TOML 表示包含原始凭据，应避免将其写入日志。
#[derive(Clone, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Config {
    /// 用于认证的 Base64 Token，省略 `Basic ` 前缀。
    pub authorization: String,
    /// 个人云账号。
    pub account: String,
    /// 存储类型，云端操作要求使用 `personal_new`。
    pub storage_type: String,
    /// 自定义上传分片大小（字节）。为 `0` 时按文件大小选用默认值。
    #[serde(default)]
    pub custom_upload_part_size: i64,
    /// 已知的个人云服务地址。为 `None` 时通过路由接口解析。
    #[serde(default)]
    pub personal_cloud_host: Option<String>,
    /// 用于换取新 Token 的凭据。
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Token 的过期时间，以 Unix 时间戳毫秒表示。
    #[serde(default)]
    pub token_expire_time: Option<i64>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("has_authorization", &!self.authorization.is_empty())
            .field("has_refresh_token", &self.refresh_token.is_some())
            .field("storage_type", &self.storage_type)
            .field("custom_upload_part_size", &self.custom_upload_part_size)
            .field("token_expire_time", &self.token_expire_time)
            .finish_non_exhaustive()
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            authorization: String::new(),
            account: String::new(),
            storage_type: PERSONAL_STORAGE_TYPE.to_owned(),
            custom_upload_part_size: 0,
            personal_cloud_host: None,
            refresh_token: None,
            token_expire_time: None,
        }
    }
}

impl Config {
    /// 返回用于展示的登录账号，隐藏大陆手机号的中间四位。不要用于身份校验。
    pub fn display_account(&self) -> Option<String> {
        let account = self.account.trim();
        if account.is_empty() {
            return None;
        }
        let number = account
            .strip_prefix("+86")
            .or_else(|| account.strip_prefix("86"))
            .unwrap_or(account);
        if number.len() == 11
            && number.starts_with('1')
            && number.bytes().all(|b| b.is_ascii_digit())
        {
            return Some(format!("{}****{}", &number[..3], &number[7..]));
        }
        Some(account.to_owned())
    }

    /// 从 TOML 字符串解析配置。解析失败时仅保留定位信息，避免错误中包含凭据。
    pub fn from_toml(text: &str) -> Result<Self, crate::ConfigError> {
        toml::from_str(text).map_err(|error| crate::ConfigError::parse(text, error))
    }

    /// 判断是否达到续期条件。
    ///
    /// 剩余有效期不超过 [`TOKEN_REFRESH_THRESHOLD_MS`]，或者过期时间缺失时返回 `true`。
    pub fn is_token_refresh_due(&self) -> bool {
        self.is_token_refresh_due_at(chrono::Utc::now().timestamp_millis())
    }

    fn is_token_refresh_due_at(&self, now_ms: i64) -> bool {
        match self.token_expire_time {
            Some(expire_time) => expire_time.saturating_sub(now_ms) <= TOKEN_REFRESH_THRESHOLD_MS,
            None => true,
        }
    }
}

#[cfg(test)]
mod refresh_tests {
    use super::*;

    #[test]
    fn refresh_threshold_includes_exactly_seven_days() {
        let now = 1_800_000_000_000;
        let seven_days = 7 * 86_400_000;
        for (remaining, expected) in [
            (None, true),
            (Some(-1), true),
            (Some(0), true),
            (Some(seven_days - 1), true),
            (Some(seven_days), true),
            (Some(seven_days + 1), false),
            (Some(30 * 86_400_000), false),
        ] {
            let config = Config {
                token_expire_time: remaining.map(|ms| now + ms),
                ..Default::default()
            };
            assert_eq!(
                config.is_token_refresh_due_at(now),
                expected,
                "{remaining:?}"
            );
        }
    }
}
