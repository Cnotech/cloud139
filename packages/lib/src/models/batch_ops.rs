use serde::Deserialize;

use super::common::BaseResp;

#[derive(Debug, Deserialize)]
pub(crate) struct BatchMoveResp {
    #[serde(flatten)]
    #[allow(dead_code)]
    pub base: BaseResp,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BatchCopyResp {
    #[serde(flatten)]
    #[allow(dead_code)]
    pub base: BaseResp,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BatchTrashResp {
    #[serde(flatten)]
    #[allow(dead_code)]
    pub base: BaseResp,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BatchRenameResp {
    #[serde(flatten)]
    #[allow(dead_code)]
    pub base: BaseResp,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BatchDeleteResp {
    #[serde(flatten)]
    #[allow(dead_code)]
    pub base: BaseResp,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ApiResult {
    #[serde(rename = "resultCode")]
    pub result_code: String,
    #[serde(rename = "resultDesc")]
    pub result_desc: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct CreateBatchOprTaskResp {
    pub result: ApiResult,
    #[serde(rename = "taskID")]
    pub task_id: String,
}
