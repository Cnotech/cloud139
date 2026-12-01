use serde::Deserialize;
#[cfg(test)]
use serde::Serialize;

#[derive(Debug, Deserialize)]
pub(crate) struct BaseResp {
    pub success: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

#[cfg(test)]
#[derive(Debug, Serialize)]
pub(crate) struct CommonAccountInfo {
    pub account: String,
    #[serde(rename = "accountType")]
    pub account_type: i32,
}
