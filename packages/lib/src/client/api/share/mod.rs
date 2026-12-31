//! 主站管理与分区访问分别校验业务状态。不要保留原始错误正文。
use super::{headers::build_personal_headers, route::query_route_policy};
use crate::config::personal::PersonalConfig;
use crate::{
    ClientError, Config,
    client::http::HttpClientWrapper,
    share::{Expiry, ShareError as E, ShareId, ShareOptions},
};
use reqwest::header::{HeaderMap, HeaderValue};
use serde_json::{Value as V, json};
use std::borrow::Cow;
use tokio::sync::OnceCell;
mod receive;
mod response;
pub(crate) use response::{Page, Receipt, Window};

const LIST: &str = "/getOutLinkList";
const CANCEL: &str = "/delOutLink";
const CREATE: &str = "/richlifeApp/devapp/IOutLink/getOutLink";
const GENERAL: &str = "/richlifeApp/devapp/IOutLink/getOutLinkGeneral";
const INFO: &str = "/richlifeApp/devapp/IOutLink/getOutLinkInfoV6";

pub(crate) struct Api<'a> {
    http: HttpClientWrapper,
    cfg: PersonalConfig<&'a Config>,
    origin: &'a str,
    route: Cow<'static, str>,
    shared: OnceCell<String>,
}
fn creation_headers(
    auth: &str,
    ts: &str,
    nonce: &str,
    sign: &str,
) -> Result<HeaderMap, ClientError> {
    let mut h = build_personal_headers(auth, ts, nonce, sign)?;
    h.insert("x-yun-userdomainid", HeaderValue::from_static("enabled"));
    Ok(h)
}
fn trusted(base: &str) -> bool {
    let Some(host) = base
        .strip_prefix("https://")
        .and_then(|s| s.strip_suffix("/yun-share"))
    else {
        return false;
    };
    host.ends_with(".yun.139.com")
        && host
            .split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
}
impl<'a> Api<'a> {
    pub(crate) fn new(
        http: &HttpClientWrapper,
        cfg: PersonalConfig<&'a Config>,
        origin: &'a str,
        route: Cow<'static, str>,
    ) -> Self {
        Self {
            http: http.for_share(),
            cfg,
            origin,
            route,
            shared: OnceCell::new(),
        }
    }
    async fn base(&self) -> Result<&str, ClientError> {
        self.shared
            .get_or_try_init(|| async {
                let routes = query_route_policy(
                    &self.http,
                    &self.route,
                    &self.cfg.account,
                    1,
                    &self.cfg.authorization,
                )
                .await?;
                let mut shared = routes
                    .into_iter()
                    .filter(|v| v.mod_name.as_deref() == Some("shared"));
                let raw = shared
                    .next()
                    .and_then(|v| v.https_url)
                    .ok_or_else(|| E::ProtocolError.error())?;
                let base = raw.trim_end_matches('/');
                let allowed = if cfg!(feature = "test-support")
                    && self.origin.starts_with("http://127.0.0.1:")
                {
                    base == format!("{}/yun-share", self.origin)
                } else {
                    trusted(base)
                };
                if !allowed || shared.next().is_some() {
                    return Err(E::ProtocolError.error());
                }
                Ok(base.to_owned())
            })
            .await
            .map(String::as_str)
    }
    fn account(&self) -> V {
        json!({"account":self.cfg.account,"accountType":1})
    }
    async fn request(&self, ep: &'static str, body: V, has_code: bool) -> Result<V, ClientError> {
        let management = matches!(ep, LIST | CANCEL);
        let url = if management {
            format!(
                "{}/orchestration/personalCloud-rebuild/outlink/v1.0{ep}",
                self.origin
            )
        } else {
            format!("{}{ep}", self.base().await?)
        };
        let v: V = self
            .http
            .signed_post(
                &self.cfg.authorization,
                &url,
                ep,
                &body,
                if ep == CREATE {
                    creation_headers
                } else {
                    build_personal_headers
                },
            )
            .await?;
        let outer = &v["code"];
        let inner = if management {
            &v["data"]["result"]["resultCode"]
        } else {
            &v["resultCode"]
        };
        if let Some(code) = [outer, inner]
            .into_iter()
            .filter_map(V::as_str)
            .find(|s| *s != "0")
        {
            let reason = match (ep, code) {
                (INFO, "9188") if has_code => E::CodeInvalid,
                (INFO, "9188" | "02080301") => E::CodeRequired,
                (INFO, "02080306") => E::CodeInvalid,
                (GENERAL | INFO, "200000727" | "02080305") => E::Cancelled,
                (GENERAL | INFO, "02080304") => E::Expired,
                // 指定好友与安全验证尚无稳定业务码，只接受明确提示。
                (GENERAL | INFO, _) => [&v["message"], &v["resultDesc"], &v["desc"]]
                    .into_iter()
                    .filter_map(V::as_str)
                    .find_map(|text| match text.trim() {
                        "无权访问" | "无权访问该分享" | "您不是指定好友" => {
                            Some(E::AccessDenied)
                        }
                        "需要安全验证" | "请完成安全验证" => {
                            Some(E::VerificationRequired)
                        }
                        _ => None,
                    })
                    .unwrap_or(E::RemoteError),
                _ => E::RemoteError,
            };
            let safe =
                (code.len() <= 16 && !code.is_empty() && code.bytes().all(|c| c.is_ascii_digit()))
                    .then_some(code);
            return Err(reason.wrap(Some(super::response::api_error(
                "分享业务返回失败".into(),
                safe,
            ))));
        }
        if v["success"] != true || outer != "0" || inner != "0" || !v["data"].is_object() {
            return Err(E::ProtocolError.error());
        }
        let mut v = v;
        Ok(v["data"].take())
    }
    pub(crate) async fn list(&self, begin: usize, end: usize) -> Result<Page, ClientError> {
        let body = json!({"getOutLinkLstReq":{
         "needSetAccount":true,"srt":1,"srtDr":0,"bNum":begin,"eNum":end,
         "qryType":1,"commonAccountInfo":self.account()
        }});
        let d = self.request(LIST, body, false).await?;
        response::page(&d["getOutLinkLstRes"])
    }
    pub(crate) async fn cancel(&self, ids: &[ShareId]) -> Result<Vec<Option<bool>>, ClientError> {
        let keys = ids.iter().map(ShareId::as_str).collect::<Vec<_>>();
        let d = self
            .request(
                CANCEL,
                json!({"delOutLinkReq":{"linkIDs":keys,"commonAccountInfo":self.account()}}),
                false,
            )
            .await?;
        Ok(response::cancellation(&d, ids))
    }
    pub(crate) async fn general(&self, id: &ShareId) -> Result<(), ClientError> {
        self.request(
            GENERAL,
            json!({"getOutLinkGeneralReq":{"account":self.cfg.account,"linkID":id.as_str()}}),
            false,
        )
        .await
        .map(|_| ())
    }
    pub(crate) async fn window(
        &self,
        id: &ShareId,
        code: &str,
        parent: &str,
        path: &str,
        begin: usize,
    ) -> Result<Window, ClientError> {
        let end = begin
            .checked_add(199)
            .filter(|&x| x <= i32::MAX as usize)
            .ok_or_else(|| E::ProtocolError.error())?;
        let body = json!({"getOutLinkInfoReq":{
         "account":self.cfg.account,"linkID":id.as_str(),"passwd":code,"pCaID":parent,
         "caSrt":1,"coSrt":1,"srtDr":0,"bNum":begin,"eNum":end
        }});
        let d = self.request(INFO, body, !code.is_empty()).await?;
        response::window(&d, path, id)
    }
    pub(crate) async fn create(
        &self,
        domain: &str,
        name: &str,
        files: &[&str],
        folders: &[&str],
        options: ShareOptions,
    ) -> Result<Receipt, ClientError> {
        self.base().await?;
        let mut body = json!({"getOutLinkReq":{
         "linkType":0,"subLinkType":0,"encrypt":1,"coIDLst":{"item":files},
         "caIDLst":{"item":folders},"pubType":1,"dedicatedName":name,"periodUnit":1,
         "viewerLst":{},"userDomainId":domain,"extInfo":{"isWatermark":0,"shareChannel":"3001"},
         "passwdAutoFill":u8::from(options.no_code),"commonAccountInfo":self.account()
        }});
        if options.expires != Expiry::Forever {
            body["getOutLinkReq"]["period"] = json!(if options.expires == Expiry::Week {
                7
            } else {
                1
            });
        }
        let d = self.request(CREATE, body, false).await.map_err(|e| {
            if E::from_error(&e) == Some(E::RemoteError) {
                e
            } else {
                E::Unconfirmed.wrap(Some(e))
            }
        })?;
        response::receipt(&d).ok_or_else(|| E::Unconfirmed.error())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trusted_routes() {
        assert!(trusted("https://shard.yun.139.com/yun-share"));
        for s in [
            "http://a.yun.139.com/yun-share",
            "https://a.yun.139.com.evil/yun-share",
            "https://a@b.yun.139.com/yun-share",
            "https://evil/?.yun.139.com/yun-share",
            "https://a.yun.139.com/hcy",
        ] {
            assert!(!trusted(s))
        }
    }
}
