use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct QueryRoutePolicyResp {
    #[cfg_attr(not(test), allow(dead_code))]
    pub success: bool,
    #[allow(dead_code)]
    pub code: String,
    #[allow(dead_code)]
    pub message: String,
    pub data: RoutePolicyData,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RoutePolicyData {
    #[serde(rename = "routePolicyList")]
    pub route_policy_list: Vec<RoutePolicy>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RoutePolicy {
    #[serde(rename = "siteID", default)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub site_id: Option<String>,
    #[serde(rename = "siteCode", default)]
    #[allow(dead_code)]
    pub site_code: Option<String>,
    #[serde(rename = "modName", default)]
    pub mod_name: Option<String>,
    #[serde(rename = "httpUrl", default)]
    #[allow(dead_code)]
    pub http_url: Option<String>,
    #[serde(rename = "httpsUrl", default)]
    pub https_url: Option<String>,
}
