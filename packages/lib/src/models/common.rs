use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct BaseResp {
    pub success: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}
