use super::{common::BaseResp, list::PersonalFileType};
use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct TrashListResp {
    #[serde(flatten)]
    pub base: BaseResp,
    pub data: Option<TrashListData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrashListData {
    pub items: Vec<TrashEntry>,
    pub next_page_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrashEntry {
    pub file_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub file_type: PersonalFileType,
    pub size: Option<i64>,
    pub trashed_at: Option<String>,
    pub remaining_time: Option<i64>,
}
