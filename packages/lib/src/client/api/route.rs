use crate::client::{api::headers::build_route_headers, http::HttpClientWrapper};
use crate::error::ClientError;
use crate::models::route::{QueryRoutePolicyResp, RoutePolicy};
use crate::protocol;

pub(super) async fn query_route_policy(
    client: &HttpClientWrapper,
    route_url: &str,
    account: &str,
    account_type: i32,
    authorization: &str,
) -> Result<Vec<RoutePolicy>, ClientError> {
    let body = serde_json::json!({
        "userInfo": {
            "userType": protocol::ROUTE_USER_TYPE,
            "accountType": account_type,
            "accountName": account
        },
        "modAddrType": protocol::ROUTE_ADDRESS_TYPE
    });
    let response: QueryRoutePolicyResp = client
        .signed_post(
            authorization,
            route_url,
            "/user/route/qryRoutePolicy",
            &body,
            build_route_headers,
        )
        .await?;
    if !response.success || !matches!(response.code.as_str(), "0" | "0000") {
        return Err(ClientError::api("云端路由查询失败".into()));
    }
    Ok(response.data.route_policy_list)
}
