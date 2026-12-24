use super::{common::BaseResp, list::PersonalEntryKind};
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
    pub items: Vec<TrashEntryResponse>,
    pub next_page_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrashEntryResponse {
    pub file_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub file_type: PersonalEntryKind,
    pub size: Option<i64>,
    pub trashed_at: Option<String>,
    pub remaining_time: Option<i64>,
}
