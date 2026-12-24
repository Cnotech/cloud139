use super::common::BaseResp;
use serde::Deserialize;

/// 搜索结果直接位于响应顶层，失败响应可能缺少分页字段。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SearchResponse {
    #[serde(flatten)]
    pub base: BaseResp,
    pub result_code: Option<i32>,
    pub count: Option<usize>,
    pub total: Option<u64>,
    pub rows: Option<Vec<SearchEntryResponse>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SearchEntryResponse {
    pub name: String,
    pub name_path: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub size: Option<i64>,
    pub updated_at: Option<String>,
}
