use super::Cloud139;
use crate::client::api::quota::UserClient;
use crate::error::ClientError;

/// 账号统一云空间的容量快照。云端按 MiB 统计，以下字段均已换算为字节。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct StorageQuota {
    /// 总容量。
    pub total_bytes: u64,
    /// 已用容量，由总容量减去剩余容量得到。
    pub used_bytes: u64,
    /// 剩余容量。
    pub free_bytes: u64,
}

impl Cloud139 {
    /// 由用户服务校验当前凭据并返回域标识。每次均请求验证，克隆共享首次确认的域，域发生变化时返回错误。不要将该标识写入日志。
    pub async fn account_domain(&self) -> Result<&str, ClientError> {
        self.account_domain_at(self.user_origin()).await
    }

    /// 向指定的受信任用户服务验证身份。此端点会收到账号凭据。
    async fn account_domain_at(&self, origin: &str) -> Result<&str, ClientError> {
        let user = UserClient {
            http: &self.http,
            origin,
            authorization: &self.config.authorization,
        };
        let id = user.domain_id().await?;
        let _ = self.user_domain_id.set(id.clone());
        if self.user_domain_id.get() != Some(&id) {
            return Err(ClientError::api("用户域标识发生变化，请重新登录".into()));
        }
        Ok(self.user_domain_id.get().unwrap())
    }

    /// 查询账号的统一云空间容量。单文件上传限制由服务端另行判断。
    ///
    /// 首次查询时获取用户域标识，后续调用与客户端克隆复用该标识。
    /// 每次调用都向云端重新查询容量。
    pub async fn quota(&self) -> Result<StorageQuota, ClientError> {
        self.quota_at(self.user_origin()).await
    }

    /// 在指定的受信任用户服务上查询容量。此端点会收到账号凭据。
    async fn quota_at(&self, origin: &str) -> Result<StorageQuota, ClientError> {
        let user = UserClient {
            http: &self.http,
            origin,
            authorization: &self.config.authorization,
        };
        let id = self
            .user_domain_id
            .get_or_try_init(|| user.domain_id())
            .await?;
        let (total, free) = user.quota_mib(id).await?;
        const MIB: u64 = 1024 * 1024;
        let total_bytes = total
            .checked_mul(MIB)
            .ok_or_else(|| ClientError::api("云空间总容量超出字节数范围".into()))?;
        // 协议层已确认剩余容量不超过总容量。
        let free_bytes = free * MIB;
        Ok(StorageQuota {
            total_bytes,
            used_bytes: total_bytes - free_bytes,
            free_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use httpmock::prelude::*;
    use serde_json::json;

    fn client() -> Cloud139 {
        Cloud139::new(Config {
            authorization: "test-auth".into(),
            ..Config::default()
        })
        .unwrap()
    }

    #[tokio::test]
    async fn quota_clones_share_domain_but_fetch_fresh_usage() {
        let server = MockServer::start();
        let status = server.mock(|when, then| {
            when.method(POST)
                .path("/user/status/query")
                .json_body(json!({}))
                .header("authorization", "Basic test-auth")
                .header_exists("mcloud-sign");
            then.json_body(json!({"success": true, "data": {"userDomainId": "test-id"}}));
        });
        let client = client();
        let other = client.clone();
        for (account, free) in [(&client, 2048_u64), (&other, 0)] {
            let mut detail = server.mock(|when, then| {
                when.method(POST)
                    .path("/user/disk/quota/detail")
                    .header("authorization", "Basic test-auth")
                    .header_exists("mcloud-sign")
                    .json_body(json!({"userDomainId": "test-id"}));
                then.json_body(json!({"success": true, "data": {
                    "diskSize": 30720, "freeDiskSize": free, "quotaList": []
                }}));
            });
            let quota = account.quota_at(&server.base_url()).await.unwrap();
            assert_eq!(quota.total_bytes, 30 << 30);
            assert_eq!(quota.free_bytes, free << 20);
            assert_eq!(quota.used_bytes, (30720 - free) << 20);
            detail.assert_calls(1);
            detail.delete();
        }
        status.assert_calls(1);
    }

    #[tokio::test]
    async fn quota_retries_failed_domain_lookup_on_next_call_and_preserves_api_codes() {
        let server = MockServer::start();
        let client = client();
        let detail = server.mock(|when, then| {
            when.path("/user/disk/quota/detail");
            then.json_body(json!({"success":false,"code":"04000015","message":"服务超时"}));
        });
        for (reply, code) in [
            (json!({"success":false,"code":"05050006"}), Some("05050006")),
            (json!({"success":true,"data":{"userDomainId":" "}}), None),
            (
                json!({"success":true,"data":{"userDomainId":"test-id"}}),
                Some("04000015"),
            ),
        ] {
            let mut status = server.mock(|when, then| {
                when.path("/user/status/query");
                then.json_body(reply);
            });
            let error = client.quota_at(&server.base_url()).await.unwrap_err();
            assert_eq!(error.api_code(), code);
            status.assert_calls(1);
            status.delete();
        }
        detail.assert_calls(1);
    }

    #[tokio::test]
    async fn quota_rejects_missing_invalid_or_overflowing_sizes() {
        let server = MockServer::start();
        let client = client();
        server.mock(|when, then| {
            when.path("/user/status/query");
            then.json_body(json!({"success":true,"data":{"userDomainId":"test-id"}}));
        });
        for data in [
            json!(null),
            json!({"diskSize":1}),
            json!({"diskSize":1,"freeDiskSize":2}),
            json!({"diskSize":1,"freeDiskSize":-1}),
            json!({"diskSize":u64::MAX,"freeDiskSize":0}),
        ] {
            let mut detail = server.mock(|when, then| {
                when.path("/user/disk/quota/detail");
                then.json_body(json!({"success":true,"data":data}));
            });
            assert!(matches!(
                client.quota_at(&server.base_url()).await,
                Err(ClientError {
                    detail: crate::ClientErrorDetail::Api(_),
                    ..
                })
            ));
            detail.delete();
        }
    }
}
