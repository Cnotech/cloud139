use crate::client::http::{RequestTrace, insert_static_headers};
use crate::config::{Config, personal::PersonalConfig};
use crate::debug;
use crate::error::ClientError;
use crate::protocol;
use reqwest::{Client, header::HeaderMap};
use serde::Deserialize;
use std::time::Duration;

/// 续期端点及整个 HTTP 请求的超时。
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct RefreshOptions<'a> {
    /// 自定义续期端点。默认使用官方端点。
    pub endpoint: Option<&'a str>,
    /// 单次请求的总超时，默认 10 秒。
    pub timeout: Duration,
}

impl std::fmt::Debug for RefreshOptions<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RefreshOptions")
            .field("custom_endpoint", &self.endpoint.is_some())
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl<'a> RefreshOptions<'a> {
    /// 指定可信的续期服务。该服务会收到账号和续期凭据。
    #[must_use]
    pub fn with_endpoint(mut self, endpoint: &'a str) -> Self {
        self.endpoint = Some(endpoint);
        self
    }

    /// 设置整个续期请求的超时。
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl Default for RefreshOptions<'_> {
    fn default() -> Self {
        Self {
            endpoint: None,
            timeout: Duration::from_secs(10),
        }
    }
}

/// 使用现有的续期凭据换取新 Token，并返回更新后的配置。
///
/// 原 Token 过期后仍可尝试续期。调用方可用 [`Config::save_to`] 持久化结果。
pub async fn refresh_token(
    config: &Config,
    options: RefreshOptions<'_>,
) -> Result<Config, ClientError> {
    refresh_personal_token(PersonalConfig::new(config)?, options).await
}

async fn refresh_personal_token(
    config: PersonalConfig<&Config>,
    options: RefreshOptions<'_>,
) -> Result<Config, ClientError> {
    debug!("开始续期 Token");

    // 注意：不要在这里做过期判断。refresh token 在 authorization 过期后仍然有效，
    // 正是靠它来换取新 token；提前判死会让唯一能自愈的路径失效。
    let refresh_token = config
        .refresh_token
        .as_deref()
        .ok_or(ClientError::new(crate::ClientErrorDetail::TokenExpired))?;

    let RefreshedToken {
        token: new_token,
        expire_seconds,
    } = request_refresh(&config.account, refresh_token, options).await?;

    let authorization = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        format!(
            "{}:{}:{}",
            protocol::PC_TOKEN_PREFIX,
            config.account,
            new_token
        ),
    );

    let expires = expire_seconds
        .checked_mul(1000)
        .filter(|ms| *ms > 0)
        .and_then(|ms| chrono::Utc::now().timestamp_millis().checked_add(ms))
        .ok_or_else(|| {
            ClientError::new(crate::ClientErrorDetail::Other(
                "续期 Token 失败，有效期无效".into(),
            ))
        })?;
    debug!("已续期 Token valid_days={}", expire_seconds / 86400);

    let mut new_config = (*config).clone();
    new_config.authorization = authorization;
    new_config.refresh_token = Some(new_token);
    new_config.token_expire_time = Some(expires);

    Ok(new_config)
}

/// 达到 [`Config::is_token_refresh_due`] 的续期条件时发起请求并返回新配置，否则返回 `None`。
pub async fn refresh_token_if_due(
    config: &Config,
    options: RefreshOptions<'_>,
) -> Result<Option<Config>, ClientError> {
    let config = PersonalConfig::new(config)?;
    if !config.is_token_refresh_due() {
        return Ok(None);
    }
    refresh_personal_token(config, options).await.map(Some)
}

struct RefreshedToken {
    token: String,
    expire_seconds: i64,
}

fn build_refresh_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    insert_static_headers(&mut headers, protocol::TOKEN_REFRESH_HEADERS);
    headers
}

fn refresh_http_client(timeout: Duration) -> Result<Client, ClientError> {
    // 总超时覆盖连接、响应头和完整响应体读取。
    Client::builder()
        .connect_timeout(Duration::from_secs(3).min(timeout))
        .timeout(timeout)
        .user_agent(protocol::TOKEN_REFRESH_USER_AGENT)
        .build()
        .map_err(ClientError::http)
}

fn build_refresh_body(account: &str, token: &str) -> String {
    format!(
        "<root><token>{}</token><account>{}</account><clienttype>{}</clienttype></root>",
        escape_text(token),
        escape_text(account),
        protocol::TOKEN_REFRESH_CLIENT_TYPE,
    )
}

fn escape_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

async fn request_refresh(
    account: &str,
    token: &str,
    options: RefreshOptions<'_>,
) -> Result<RefreshedToken, ClientError> {
    let url = options.endpoint.unwrap_or(protocol::AUTH_TOKEN_REFRESH_URL);
    let client = refresh_http_client(options.timeout)?;
    let request = client
        .post(url)
        .headers(build_refresh_headers())
        .body(build_refresh_body(account, token))
        .build()
        .map_err(ClientError::http)?;
    let trace = RequestTrace::start("POST", "token_refresh");
    let mut status = None;
    let result = async {
        let response = client.execute(request).await?;
        status = Some(response.status());
        response.error_for_status()?.text().await
    }
    .await;
    if status.is_some_and(|code| code.is_client_error() || code.is_server_error()) {
        trace.record(status, "http_error");
    } else {
        trace.finish(status, &result);
    }
    let text = result.map_err(ClientError::http)?;
    if let Some(status) = status.filter(|s| !s.is_success()) {
        return Err(ClientError::new(crate::ClientErrorDetail::Api(
            crate::error::ApiError::status("续期服务响应状态异常".into(), status.as_u16()),
        )));
    }
    parse_refresh_response(&text, token)
}

fn parse_refresh_response(
    text: &str,
    submitted_token: &str,
) -> Result<RefreshedToken, ClientError> {
    #[derive(Deserialize)]
    #[serde(rename = "root")]
    struct RefreshResp {
        #[serde(rename = "return")]
        return_code: String,
        #[serde(default)]
        desc: String,
        #[serde(default)]
        token: String,
        #[serde(default, rename = "expiretime")]
        expire_time: Option<i64>,
    }

    let refresh_resp: RefreshResp = serde_xml_rs::from_str(text).map_err(|_| {
        ClientError::new(crate::ClientErrorDetail::Other(
            "无法解析 Token 续期响应".into(),
        ))
    })?;

    if refresh_resp.return_code != protocol::TOKEN_REFRESH_SUCCESS_CODE {
        let code = refresh_resp.return_code.as_str();
        let code = (!code.is_empty()
            && code.len() <= 16
            && code.bytes().all(|value| value.is_ascii_digit())
            && code != submitted_token
            && code != refresh_resp.token)
            .then_some(code);
        let mut description = refresh_resp.desc;
        for credential in [submitted_token, &refresh_resp.token] {
            if !credential.is_empty() {
                description = description.replace(credential, "[凭据已隐藏]");
            }
        }
        return Err(ClientError::new(crate::ClientErrorDetail::Api(
            crate::error::ApiError::new(
                format!(
                    "续期 Token 失败 code={} desc={description}",
                    code.unwrap_or("unknown")
                ),
                code,
            ),
        )));
    }

    if refresh_resp.token.trim().is_empty() {
        return Err(ClientError::new(crate::ClientErrorDetail::Other(
            "续期 Token 失败，响应未返回有效 Token".into(),
        )));
    }

    let expire_seconds = refresh_resp.expire_time.ok_or_else(|| {
        ClientError::new(crate::ClientErrorDetail::Other(
            "续期 Token 失败，响应未返回有效期".into(),
        ))
    })?;
    Ok(RefreshedToken {
        token: refresh_resp.token,
        expire_seconds,
    })
}
