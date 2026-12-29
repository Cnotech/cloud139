//! 登录、解析和续期凭据。

mod login;
pub(crate) mod refresh;
pub(crate) mod token;
mod web;

pub use login::login;

/// 仅供离线登录测试，通过回环模拟服务查询个人云路由。
#[cfg(feature = "test-support")]
pub async fn login_for_test(
    token: &str,
    endpoint: crate::TestEndpoint,
) -> Result<crate::Config, crate::ClientError> {
    let url = format!("{}/user/route/qryRoutePolicy", endpoint.origin());
    login::login_with_route_url(token, &url).await
}

pub use refresh::{RefreshOptions, refresh_token, refresh_token_if_due};
pub use token::parse_login_token;
pub use web::QrLogin;
