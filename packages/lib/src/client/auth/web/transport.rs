use super::codec;
use crate::client::api::headers::{MCLOUD_CLIENT, login_headers};
use crate::client::http::{RequestTrace, calc_sign};
use crate::error::{ApiError, ClientError};
use crate::protocol::{self, LOGIN_KEY_PATH, LOGIN_PATH};
use crate::utils::crypto::generate_rand_str;
use anyhow::Context;
use reqwest::Client;
use serde_json::{Value, json};
use std::time::Duration;

pub(super) struct WebClient {
    http: Client,
    pub(super) device: String,
    secret: String,
    wrapped_key: String,
    pub(super) web_origin: String,
    pub(super) user_origin: String,
    pub(super) route_url: String,
}

impl WebClient {
    pub(super) fn new() -> Result<Self, ClientError> {
        let device = hex::encode(rand::random::<[u8; 16]>());
        let http = Client::builder()
            .default_headers(login_headers(&device)?)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(ClientError::http)?;
        Ok(Self {
            http,
            device,
            secret: generate_rand_str(16),
            wrapped_key: String::new(),
            web_origin: protocol::WEB_ORIGIN.into(),
            user_origin: protocol::USER_ORIGIN.into(),
            route_url: protocol::ROUTE_POLICY_URL.into(),
        })
    }

    pub(super) async fn get_key(&mut self) -> Result<(), ClientError> {
        let data = self
            .post(
                LOGIN_KEY_PATH,
                &json!({"clientCode": MCLOUD_CLIENT, "type": 1}),
                Duration::from_secs(30),
            )
            .await?;
        let public_key = data["publicKey"]
            .as_str()
            .or_else(|| data.as_str())
            .ok_or_else(|| ClientError::api("登录响应缺少公钥".into()))?;
        self.wrapped_key = codec::wrap_key(public_key, &self.secret)
            .context("无法封装登录会话密钥")
            .map_err(ClientError::from_anyhow)?;
        Ok(())
    }

    pub(super) async fn post(
        &self,
        path: &'static str,
        body: &Value,
        timeout: Duration,
    ) -> Result<Value, ClientError> {
        let origin = if path == LOGIN_KEY_PATH {
            &self.web_origin
        } else {
            &self.user_origin
        };
        let payload = body.to_string();
        let ts = chrono::Local::now()
            .format(protocol::SIGNATURE_TIME_FORMAT)
            .to_string();
        let nonce = generate_rand_str(protocol::SIGNATURE_NONCE_LENGTH);
        // 签名按原始 JSON 计算，扫码轮询时再对传输正文加密。
        let sign = calc_sign(&payload, &ts, &nonce);
        let request = self
            .http
            .post(format!("{origin}{path}"))
            .timeout(timeout)
            .header(protocol::SIGNATURE_HEADER, format!("{ts},{nonce},{sign}"))
            .header("mcloud-skey", &self.wrapped_key);
        let request = if path == LOGIN_KEY_PATH {
            request.body(payload)
        } else {
            request
                .header("hcy-cool-flag", "1")
                .body(codec::encode(&payload))
        };
        let trace = RequestTrace::start("POST", path);
        let mut status = None;
        let result = async {
            let response = request.send().await?;
            status = Some(response.status());
            response.error_for_status()?.bytes().await
        }
        .await;
        let result = result.map(|bytes| codec::decode(&bytes, path == LOGIN_PATH));
        match &result {
            Ok(Err(_)) => trace.record(status, "decode_error"),
            _ => trace.finish(status, &result),
        }
        let response = result
            .map_err(ClientError::http)?
            .context("无法解析登录接口响应")
            .map_err(ClientError::from_anyhow)?;
        response_data(response)
    }
}

fn response_data(mut response: Value) -> Result<Value, ClientError> {
    // 网关、业务层和登录结果都可能带码，外层成功不能掩盖内层失败。
    let mut success = response["success"] == true;
    for (field, expected) in [
        (&response["statusCode"], "200"),
        (&response["mcsCode"], "0"),
        (&response["data"]["result"]["resultCode"], "0"),
        (&response["code"], "0"),
        (&response["resultCode"], "0"),
    ] {
        if field.is_null() {
            continue;
        }
        let code = match field {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            _ => return Err(ClientError::api("登录响应状态异常".into())),
        };
        if code != expected && !(expected == "0" && code == "0000") {
            return Err(login_error(&code));
        }
        success = true;
    }
    if !success || response["success"] == false {
        return Err(ClientError::api("登录请求未成功".into()));
    }
    Ok(response["data"].take())
}

fn login_error(code: &str) -> ClientError {
    // 不输出服务端原文，它可能包含账号或会话凭据。
    let message = match code {
        "200059541" => "等待扫码",
        "200059548" => "请在手机上确认登录",
        "200059542" => "二维码已失效，请重新扫码登录",
        "200059549" => "已取消扫码登录",
        "200059543" | "200059545" | "200059546" | "200059547" => "扫码登录失败，请重新扫码",
        "200059554" | "200059516" | "200059526" | "200059537" | "200059540" => {
            "需要额外验证，请前往 https://yun.139.com/ 完成登录"
        }
        "429999001" => "操作过于频繁，请稍后再试",
        "429999006" => "当前网络访问异常，无法登录",
        _ => "登录请求被拒绝",
    };
    ClientError::new(crate::ClientErrorDetail::Api(ApiError::new(
        message.into(),
        Some(code),
    )))
}
