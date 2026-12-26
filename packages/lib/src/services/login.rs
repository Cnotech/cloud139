//! 验证登录 Token 并生成个人云配置。

use super::list::{ListPages, ListPagesOptions};
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::Target;
use crate::{info, protocol};

/// 解析登录 Token，通过读取云端根目录验证凭据，再返回配置。
///
/// 接受 Base64 凭据或带 `Basic ` 前缀的完整值。
/// 调用方可用 [`Config::save_to`] 将配置保存到指定路径。
pub async fn login(token: &str) -> Result<Config, ClientError> {
    login_with_route_url(token, protocol::ROUTE_POLICY_URL).await
}

pub(crate) async fn login_with_route_url(
    token: &str,
    route_url: &str,
) -> Result<Config, ClientError> {
    let mut config = PersonalConfig::new(crate::client::auth::token::parse_login_token(token)?)?;
    info!("正在校验 Token 可用性 (ls /) ...");
    let client = HttpClientWrapper::new()?;
    let host = client
        .resolve_personal_cloud_host_at(config.as_ref(), route_url)
        .await?;
    config.set_cloud_host(host);
    let validated = async {
        let mut pages = ListPages::new(
            config.as_ref(),
            &client,
            &Target::Path("/".into()),
            ListPagesOptions::default().with_page_size(10),
        )
        .await?;
        pages.next_page().await
    };
    validated
        .await
        .map_err(|error| error.context("登录校验失败"))?;
    Ok(config.into_inner())
}

#[cfg(test)]
mod tests {
    use super::{login, login_with_route_url};
    use crate::error::ClientError;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use httpmock::{Mock, prelude::*};
    use serde_json::json;

    const ROUTE_PATH: &str = "/user/route/qryRoutePolicy";
    const ACCOUNT: &str = "test-account";
    const TOKEN_INFO: &str = "mock|refresh|token|1800000000000";

    fn test_token() -> String {
        STANDARD.encode(format!("mock:{ACCOUNT}:{TOKEN_INFO}"))
    }

    fn mock_route(server: &MockServer) -> Mock<'_> {
        server.mock(|when, then| {
            when.method(POST)
                .path(ROUTE_PATH)
                .json_body_includes(json!({"userInfo": {"accountName": ACCOUNT}}).to_string());
            then.json_body(json!({
                "success": true,
                "code": "0000",
                "message": "",
                "data": {
                    "routePolicyList": [
                        {"modName": "personal", "httpsUrl": server.base_url()}
                    ]
                }
            }));
        })
    }

    #[tokio::test]
    async fn login_rejects_invalid_token() {
        let error = login("!").await.unwrap_err();
        assert!(matches!(
            error,
            ClientError::Other(message) if message == "Token 格式错误，无法解析"
        ));
    }

    #[tokio::test]
    async fn login_propagates_route_failure() {
        let server = MockServer::start();
        let route = server.mock(|when, then| {
            when.method(POST).path(ROUTE_PATH);
            then.status(503);
        });

        let error = login_with_route_url(&test_token(), &server.url(ROUTE_PATH))
            .await
            .unwrap_err();
        assert_eq!(error.http_status(), Some(503));
        route.assert_calls(1);
    }

    #[tokio::test]
    async fn login_rejects_failed_root_listing() {
        let server = MockServer::start();
        let route = mock_route(&server);
        let root = server.mock(|when, then| {
            when.method(POST)
                .path("/file/list")
                .json_body_includes(r#"{"parentFileId":"/"}"#);
            then.json_body(json!({"success": false, "message": "模拟服务端拒绝凭据"}));
        });

        let error = login_with_route_url(&test_token(), &server.url(ROUTE_PATH))
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "登录校验失败: API 错误: 模拟服务端拒绝凭据"
        );
        route.assert_calls(1);
        root.assert_calls(1);
    }

    #[tokio::test]
    async fn login_returns_resolved_config_after_root_listing() {
        let server = MockServer::start();
        let token = test_token();
        let route = mock_route(&server);
        let root = server.mock(|when, then| {
            when.method(POST)
                .path("/file/list")
                .header("Authorization", format!("Basic {token}"))
                .json_body_includes(
                    json!({
                        "parentFileId": "/",
                        "pageInfo": {"pageCursor": "", "pageSize": 10}
                    })
                    .to_string(),
                );
            then.json_body(json!({
                "success": true,
                "data": {"items": [], "nextPageCursor": ""}
            }));
        });

        let config = login_with_route_url(&format!("Basic {token}"), &server.url(ROUTE_PATH))
            .await
            .unwrap();
        assert_eq!(config.account, ACCOUNT);
        assert_eq!(config.authorization, token);
        assert_eq!(config.refresh_token.as_deref(), Some(TOKEN_INFO));
        assert_eq!(config.token_expire_time, Some(1_800_000_000_000));
        assert_eq!(config.personal_cloud_host, Some(server.base_url()));
        route.assert_calls(1);
        root.assert_calls(1);
    }
}
