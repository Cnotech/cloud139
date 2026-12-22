//! 账号统一云空间使用用户服务地址，独立于个人云文件路由。

use super::headers::build_personal_headers;
use super::response::{is_response_successful, json_api_error};
use crate::client::http::HttpClientWrapper;
use crate::error::ClientError;
use crate::protocol;
use serde_json::{Value, json};

pub(crate) struct UserClient<'a> {
    pub(crate) http: &'a HttpClientWrapper,
    pub(crate) origin: &'a str,
    pub(crate) authorization: &'a str,
}

impl UserClient<'_> {
    async fn request(
        &self,
        endpoint: &'static str,
        body: Value,
        operation: &str,
    ) -> Result<Value, ClientError> {
        let response = self
            .http
            .signed_post(
                self.authorization,
                &format!("{}{endpoint}", self.origin),
                endpoint,
                &body,
                build_personal_headers,
            )
            .await?;
        if !is_response_successful(&response) {
            return Err(json_api_error(operation, &response, "用户服务请求失败"));
        }
        Ok(response)
    }

    pub(crate) async fn domain_id(&self) -> Result<String, ClientError> {
        let response = self
            .request(protocol::USER_STATUS, json!({}), "查询账号状态失败")
            .await?;
        response["data"]["userDomainId"]
            .as_str()
            .filter(|id| !id.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| ClientError::api("账号状态缺少用户域标识".into()))
    }

    pub(crate) async fn quota_mib(&self, domain_id: &str) -> Result<(u64, u64), ClientError> {
        let response = self
            .request(
                protocol::QUOTA_DETAIL,
                json!({"userDomainId": domain_id}),
                "查询云空间容量失败",
            )
            .await?;
        let data = &response["data"];
        match (data["diskSize"].as_u64(), data["freeDiskSize"].as_u64()) {
            (Some(total), Some(free)) if free <= total => Ok((total, free)),
            _ => Err(ClientError::api("云空间总容量或剩余容量无效".into())),
        }
    }
}
