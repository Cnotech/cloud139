//! 搜索和文件列表分属两个路由模块，共用一次路由查询。

use super::headers::build_search_headers;
use super::personal::client::{ListingRetry, PersonalClient};
use super::response::require_success;
use super::route::query_route_policy;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::entry::{Target, check_id};
use crate::models::search::{SearchEntryResponse, SearchResponse};
use crate::protocol;
use serde_json::json;
use std::ops::RangeInclusive;

pub(crate) async fn search_page(
    config: PersonalConfig<&Config>,
    http: &HttpClientWrapper,
    route_url: &str,
    target: Target,
    keyword: &str,
    window: RangeInclusive<i32>,
) -> Result<(String, u64, Vec<SearchEntryResponse>), ClientError> {
    target.check_lookup(http.id_lookup_policy)?;
    let routes = query_route_policy(
        http,
        route_url,
        &config.account,
        protocol::PERSONAL_ACCOUNT_TYPE,
        &config.authorization,
    )
    .await?;
    let host = |module: &str| {
        routes
            .iter()
            .filter(|route| route.mod_name.as_deref() == Some(module))
            .filter_map(|route| route.https_url.as_deref())
            .find(|url| !url.trim().is_empty())
    };
    let search = host(protocol::SEARCH_MODULE)
        .ok_or_else(|| ClientError::api("未找到搜索服务地址".into()))?;
    let mut conditions = json!({"type": 0, "keyword": keyword, "owner": config.account});
    let path = if matches!(&target, Target::Path(path) if path == "/") {
        "/".to_owned()
    } else {
        let personal = config
            .personal_cloud_host
            .as_deref()
            .or_else(|| host(protocol::PERSONAL_MODULE))
            .ok_or_else(|| ClientError::api("未找到个人云地址".into()))?;
        let client = PersonalClient::with_host(config, personal, http, ListingRetry::None);
        let (path, folder) = match target {
            Target::Id(id) => client.locate(&id).await?,
            known => {
                let (path, expected) = known.into_path()?;
                let folder = client
                    .resolve_path(&path)
                    .await?
                    .ok_or(ClientError::new(crate::ClientErrorDetail::FileNotFound))?;
                check_id(
                    expected.as_deref(),
                    folder
                        .file_id
                        .as_deref()
                        .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?,
                )?;
                (path, folder)
            }
        };
        if !folder.is_folder() {
            return Err(ClientError::new(
                crate::ClientErrorDetail::RemoteNotDirectory {
                    path: path.to_owned(),
                },
            ));
        }
        // 网页在多级目录中也只传递目标目录的单个 ID。
        let id = folder
            .file_id
            .filter(|id| protocol::is_non_root_file_id(id))
            .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
        conditions["fullFileIdPath"] = json!(id);
        path
    };
    let body = json!({
        "conditions": conditions,
        "showInfo": {
            "returnTotalCountFlag": true, "sortInfos": [],
            "startNum": window.start(), "stopNum": window.end()
        }
    });
    let url = format!("{}{}", search.trim_end_matches('/'), protocol::SEARCH_FILE);
    let response: SearchResponse = http
        .signed_post(
            &config.authorization,
            &url,
            protocol::SEARCH_FILE,
            &body,
            build_search_headers,
        )
        .await?;
    let mut base = response.base;
    if let Some(code) = response.result_code.filter(|code| *code != 0) {
        base.success = false;
        if base.code.as_deref().is_none_or(|value| value == "0") {
            base.code = Some(code.to_string());
        }
    }
    require_success(base, "搜索失败")?;
    let (Some(total), Some(count), Some(rows)) = (response.total, response.count, response.rows)
    else {
        return Err(ClientError::api("搜索响应缺少分页数据".into()));
    };
    if count != rows.len() || count > window.count() || count as u64 > total {
        return Err(ClientError::api("搜索响应条数异常".into()));
    }
    Ok((path, total, rows))
}
