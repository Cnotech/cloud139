//! 网页扫码登录会话、轮询和个人云凭据校验。

mod codec;
mod transport;

use self::transport::WebClient;
use crate::config::Config;
use crate::error::ClientError;
use crate::protocol::{LOGIN_PATH, PC_TOKEN_PREFIX, WEB_ORIGIN};
use crate::services::login::login_with_route_url;
use crate::utils::crypto::generate_rand_str;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use tokio::time::{Duration, Instant, sleep, sleep_until, timeout_at};

const POLL_INTERVAL: Duration = Duration::from_secs(2);
const MAX_POLL_RETRIES: u32 = 3;

/// 一次扫码登录会话，包含临时凭据。请勿记录二维码内容。
pub struct QrLogin {
    client: WebClient,
    session: String,
    deadline: Instant,
}

impl QrLogin {
    /// 创建有效期为五分钟的扫码会话。
    pub async fn start() -> Result<Self, ClientError> {
        Self::start_with(WebClient::new()?).await
    }

    /// 仅用于离线扫码测试，公钥、扫码与路由均由回环模拟服务提供。
    #[cfg(feature = "test-support")]
    pub async fn start_for_test(endpoint: crate::TestEndpoint) -> Result<Self, ClientError> {
        let origin = endpoint.origin();
        let mut client = WebClient::new()?;
        client.web_origin = origin.to_owned();
        client.user_origin = origin.to_owned();
        client.route_url = format!("{origin}/user/route/qryRoutePolicy");
        Self::start_with(client).await
    }

    async fn start_with(mut client: WebClient) -> Result<Self, ClientError> {
        client.get_key().await?;
        Ok(Self {
            client,
            session: generate_rand_str(16),
            deadline: Instant::now() + Duration::from_secs(300),
        })
    }

    /// 返回要在受信任终端展示的二维码内容。
    pub fn url(&self) -> String {
        format!(
            "{WEB_ORIGIN}/w/#/qrcLogin?sID={}&dID={}&cType=9",
            self.session, self.client.device
        )
    }

    /// 等待手机确认后校验凭据。首次观察到已扫码状态时调用回调。
    pub async fn wait(self, on_scanned: impl FnOnce()) -> Result<Config, ClientError> {
        self.wait_with_confirmation(on_scanned, || {}).await
    }

    /// 分别通知已扫码和已确认。手机快速确认时可能只收到确认通知。
    /// 确认后仍需校验凭据，以返回结果为准。
    pub async fn wait_with_confirmation(
        self,
        on_scanned: impl FnOnce(),
        on_confirmed: impl FnOnce(),
    ) -> Result<Config, ClientError> {
        let body = json!({
            "msisdn": "", "random": "", "dycpwd": self.session,
            "cpid": 292, "clienttype": 670, "version": "mCloud_4.3.0_536",
            "pintype": 21, "secinfo": codec::sec_info(&self.session),
            "loginMode": "0", "extInfo": {}
        });
        let mut notify = Some(on_scanned);
        let poll = async {
            loop {
                match self.poll_status(&body).await {
                    Ok(data) => return login_token(&data),
                    Err(error) => match error.api_code() {
                        Some("200059541") => {
                            crate::debug!("等待扫码 event=qr_poll state=waiting");
                        }
                        Some("200059548") => {
                            crate::debug!("等待手机确认 event=qr_poll state=scanned");
                            if let Some(callback) = notify.take() {
                                callback();
                            }
                        }
                        _ => return Err(error),
                    },
                }
                sleep(POLL_INTERVAL).await;
            }
        };
        let token = timeout_at(self.deadline, poll)
            .await
            .map_err(|_| {
                crate::debug!("扫码等待已到期 event=qr_poll state=expired");
                ClientError::api("二维码已失效，请重新扫码登录".into())
            })?
            .inspect_err(|_| crate::debug!("扫码轮询失败 event=qr_poll state=failed"))?;
        crate::debug!(
            "收到登录确认 event=qr_poll state=confirmed scan_observed={}",
            notify.is_none()
        );
        on_confirmed();
        crate::debug!("开始校验扫码登录凭据 event=qr_verify_start");
        let result = login_with_route_url(&token, &self.client.route_url).await;
        crate::debug!("扫码登录校验结束 event=qr_verify_end ok={}", result.is_ok());
        result
    }

    async fn poll_status(&self, body: &Value) -> Result<Value, ClientError> {
        let mut retries = 0;
        loop {
            let next_poll = Instant::now() + POLL_INTERVAL;
            // 首次请求只等一个轮询间隔，重试时为慢连接多留一个间隔。
            let timeout = if retries == 0 {
                POLL_INTERVAL
            } else {
                POLL_INTERVAL * 2
            };
            let error = match self.client.post(LOGIN_PATH, body, timeout).await {
                Err(error) if error.is_transient() => error,
                result => return result,
            };
            if retries == MAX_POLL_RETRIES {
                let message = if error.is_timeout() {
                    "查询扫码状态超时"
                } else {
                    "查询扫码状态时网络连接失败"
                };
                return Err(ClientError::Retried {
                    attempts: retries,
                    source: Box::new(error),
                }
                .context(message));
            }
            retries += 1;
            crate::debug!(
                "重新查询扫码状态 event=qr_retry retry={retries} limit={MAX_POLL_RETRIES} timeout={}",
                error.is_timeout()
            );
            // 短暂断连时限制请求频率，已等满间隔的超时请求可立即重试。
            sleep_until(next_poll).await;
        }
    }
}

fn login_token(data: &Value) -> Result<String, ClientError> {
    let account = data["account"]
        .as_str()
        .filter(|s| !s.is_empty() && !s.contains(':'));
    let token = data["token"].as_str().filter(|s| !s.is_empty());
    let (Some(account), Some(token)) = (account, token) else {
        return Err(ClientError::api("登录响应缺少账号或凭据".into()));
    };
    Ok(STANDARD.encode(format!("{PC_TOKEN_PREFIX}:{account}:{token}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::http::calc_sign;
    use crate::protocol::LOGIN_KEY_PATH;
    use httpmock::{HttpMockRequest, HttpMockResponse, Mock, prelude::*};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const PHONE: &str = "13800138000";
    const PUBLIC_KEY: &str = "MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQC1wXuue7rq+f4tdtkpjjgtihrAeR9ivCAj7WvGaJC/KRuXicBHmZ9hvfoicyfHkIHpSCjXG3MGCBvM73WVR0//J1hNoMXr2QLxvnDmIk9AC7N37SsLdqW9Oc5/xT0lceSM/N2bm9YynCjtJZYJiFIPX5mCQlPoGOwN5GXClEnY6wIDAQAB";
    // 使用独立实现编码的虚构账号与凭据，覆盖内层十六进制响应。
    const LOGIN_DATA: &str = "3e50db44c18af6c599f4f6f83def5f40b33ea15a92f844a835425147ab572cacac62c78e1e6ea4d83abb9885ea61bc7727b5b3d1f9dd07b8d6458390de78bf13";

    fn client(server: &MockServer) -> WebClient {
        let mut client = WebClient::new().unwrap();
        client.web_origin = server.base_url();
        client.user_origin = server.base_url();
        client.route_url = server.url("/route");
        client
    }

    fn key(server: &MockServer) -> Mock<'_> {
        server.mock(|when, then| {
            when.method(POST)
                .path(LOGIN_KEY_PATH)
                .header_missing("authorization")
                .header_missing("hcy-cool-flag")
                .json_body(json!({"clientCode":"10701","type":1}));
            then.json_body(json!({"code":"0000","data":{"publicKey":PUBLIC_KEY}}));
        })
    }

    fn verification(server: &MockServer) -> Mock<'_> {
        let token = STANDARD.encode(format!("pc:{PHONE}:a|b|c|1800000000000"));
        server.mock(|when, then| {
            when.method(POST)
                .path("/route")
                .header("authorization", format!("Basic {token}"));
            then.json_body(json!({"code":"0000","success":true,"message":"","data":{
                "routePolicyList":[{"modName":"personal","httpsUrl":server.base_url()}]
            }}));
        });
        server.mock(|when, then| {
            when.method(POST)
                .path("/file/list")
                .header("authorization", format!("Basic {token}"))
                .json_body_includes(r#"{"parentFileId":"/"}"#);
            then.json_body(json!({"success":true,"data":{"items":[],"nextPageCursor":""}}));
        })
    }

    fn signed_body(req: &HttpMockRequest) -> Value {
        let headers = req.headers();
        assert!(!headers.contains_key("authorization"));
        assert_eq!(headers["hcy-cool-flag"], "1");
        assert_eq!(
            STANDARD
                .decode(headers["mcloud-skey"].as_bytes())
                .unwrap()
                .len(),
            128
        );
        assert!(!req.body_ref().starts_with(b"{"));
        // 按签名时的原文校验。
        let body = String::from_utf8(codec::decrypt_body(req.body_ref()).unwrap()).unwrap();
        let parts: Vec<_> = headers["mcloud-sign"]
            .to_str()
            .unwrap()
            .split(',')
            .collect();
        assert_eq!(parts[2], calc_sign(&body, parts[0], parts[1]));
        serde_json::from_str(&body).unwrap()
    }

    #[tokio::test]
    async fn qr_polls_one_session_until_mobile_confirmation() {
        let server = MockServer::start();
        let key = key(&server);
        let root = verification(&server);
        let qr = QrLogin::start_with(client(&server)).await.unwrap();
        let id = qr.session.clone();
        let device = qr.client.device.clone();
        assert_eq!(id.len(), 16);
        assert_eq!(device.len(), 32);
        assert_eq!(
            qr.url(),
            format!("https://yun.139.com/w/#/qrcLogin?sID={id}&dID={device}&cType=9")
        );
        let poll = server.mock(|when, then| {
            when.method(POST).path(LOGIN_PATH);
            let count = AtomicUsize::new(0);
            then.respond_with(move |req| {
                let body = signed_body(req);
                assert_eq!(body["dycpwd"], id);
                assert_eq!(body["msisdn"], "");
                assert_eq!(body["pintype"], 21);
                assert_eq!(body["extInfo"], json!({}));
                assert!(
                    req.headers()["x-deviceinfo"]
                        .to_str()
                        .unwrap()
                        .contains(&device)
                );
                assert_eq!(body["secinfo"], codec::sec_info(&id));
                let response = match count.fetch_add(1, Ordering::Relaxed) {
                    0 => json!({"code":"200059541","success":false}).to_string(),
                    1 | 2 => {
                        json!({"code":"0","data":{"result":{"resultCode":200059548}}}).to_string()
                    }
                    _ => codec::encode(&json!({"code":"0000","data":LOGIN_DATA}).to_string()),
                };
                HttpMockResponse::builder()
                    .status(200)
                    .body(response)
                    .build()
            });
        });
        let mut scanned = 0;
        let config = qr.wait(|| scanned += 1).await.unwrap();
        assert_eq!(scanned, 1);
        assert_eq!(config.account, PHONE);
        assert_eq!(config.token_expire_time, Some(1800000000000));
        assert_eq!(config.personal_cloud_host, Some(server.base_url()));
        key.assert_calls(1);
        poll.assert_calls(4);
        root.assert_calls(1);
    }

    #[tokio::test]
    async fn qr_direct_confirmation_clears_prompt_before_verification() {
        let server = MockServer::start();
        let _key = key(&server);
        let root = verification(&server);
        let qr = QrLogin::start_with(client(&server)).await.unwrap();
        let login = server.mock(|when, then| {
            when.method(POST).path(LOGIN_PATH);
            then.json_body(json!({"code":"0000","data":LOGIN_DATA}));
        });
        let mut confirmed = false;
        qr.wait_with_confirmation(
            || panic!(),
            || {
                root.assert_calls(0);
                confirmed = true;
            },
        )
        .await
        .unwrap();
        assert!(confirmed);
        login.assert_calls(1);
        root.assert_calls(1);
    }

    #[tokio::test]
    async fn qr_recovers_from_timeout_in_the_same_session() {
        let server = MockServer::start();
        let key = key(&server);
        let root = verification(&server);
        let qr = QrLogin::start_with(client(&server)).await.unwrap();
        let id = qr.session.clone();
        let stalled = server.mock(|when, then| {
            let count = AtomicUsize::new(0);
            when.method(POST).path(LOGIN_PATH).is_true(move |req| {
                assert_eq!(signed_body(req)["dycpwd"], id);
                count.fetch_add(1, Ordering::Relaxed) == 0
            });
            then.delay(Duration::from_secs(3)).status(500);
        });
        let poll = server.mock(|when, then| {
            when.method(POST).path(LOGIN_PATH);
            let count = AtomicUsize::new(0);
            then.respond_with(move |_| {
                let response = match count.fetch_add(1, Ordering::Relaxed) {
                    0 => json!({"code":"200059548"}),
                    _ => json!({"code":"0000","data":LOGIN_DATA}),
                };
                HttpMockResponse::builder()
                    .status(200)
                    .body(response.to_string())
                    .build()
            });
        });
        let mut scanned = 0;
        let config = qr.wait(|| scanned += 1).await.unwrap();
        assert_eq!(scanned, 1);
        assert_eq!(config.account, PHONE);
        key.assert_calls(1);
        stalled.assert_calls(1);
        poll.assert_calls(2);
        root.assert_calls(1);
    }

    #[tokio::test]
    async fn qr_stops_after_consecutive_timeouts() {
        let server = MockServer::start();
        let _key = key(&server);
        let poll = server.mock(|when, then| {
            when.method(POST).path(LOGIN_PATH);
            then.delay(Duration::from_secs(6)).status(500);
        });
        let qr = QrLogin::start_with(client(&server)).await.unwrap();
        let error = qr.wait(|| panic!()).await.unwrap_err();
        assert!(error.is_timeout());
        assert!(error.to_string().contains("查询扫码状态超时"));
        poll.assert_calls(4);
    }

    #[tokio::test]
    async fn qr_stops_on_cancellation_expiration_or_unknown_failure() {
        for code in ["200059549", "200059542", "200059545", "99999"] {
            let server = MockServer::start();
            let _key = key(&server);
            let poll = server.mock(|when, then| {
                when.method(POST).path(LOGIN_PATH);
                then.json_body(json!({"success":false,"code":code,"message":"secret"}));
            });
            let qr = QrLogin::start_with(client(&server)).await.unwrap();
            let err = qr.wait(|| panic!()).await.unwrap_err();
            assert_eq!(err.api_code(), Some(code));
            assert!(!err.to_string().contains("secret"));
            poll.assert_calls(1);
        }
    }

    #[tokio::test]
    async fn qr_local_deadline_bounds_the_next_poll() {
        let server = MockServer::start();
        let _key = key(&server);
        let poll = server.mock(|when, then| {
            when.method(POST).path(LOGIN_PATH);
            then.json_body(json!({"code":"200059541"}));
        });
        let mut qr = QrLogin::start_with(client(&server)).await.unwrap();
        qr.deadline = Instant::now() + Duration::from_millis(500);
        let err = qr.wait(|| panic!()).await.unwrap_err();
        assert!(err.to_string().contains("失效"));
        poll.assert_calls(1);
    }

    #[tokio::test]
    async fn invalid_login_responses_never_reach_the_route_service() {
        for response in [
            "not-base64",
            "AA==",
            r#"{"success":true,"data":"not-hex"}"#,
            r#"{"success":true,"data":{"account":"test"}}"#,
            r#"{"statusCode":429999001,"data":null}"#,
        ] {
            let server = MockServer::start();
            let _key = key(&server);
            let _login = server.mock(|when, then| {
                when.method(POST).path(LOGIN_PATH);
                then.body(response);
            });
            let route = server.mock(|when, then| {
                when.path("/route");
                then.status(500);
            });
            let qr = QrLogin::start_with(client(&server)).await.unwrap();
            let error = qr
                .wait_with_confirmation(|| panic!(), || panic!())
                .await
                .unwrap_err();
            assert!(!error.to_string().contains(response));
            route.assert_calls(0);
        }
    }
}
