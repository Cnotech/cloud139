use crate::{error::ClientError, models::common::BaseResp, protocol::is_retryable_code};
use serde_json::Value;

pub(super) fn is_response_successful(response: &Value) -> bool {
    response.get("success").and_then(Value::as_bool) == Some(true)
}

/// 批量接口可能在响应中为各条目分别返回成功标记。
pub(super) fn is_mutation_successful(response: &Value) -> bool {
    fn no_failure(value: &Value) -> bool {
        match value {
            Value::Object(map) => {
                map.get("success").and_then(Value::as_bool) != Some(false)
                    && map.values().all(no_failure)
            }
            Value::Array(items) => items.iter().all(no_failure),
            _ => true,
        }
    }

    is_response_successful(response) && no_failure(response)
}

pub(super) fn format_api_error(operation: &str, message: &str, code: Option<&str>) -> String {
    match code {
        Some(code) => format!("{operation}: {message}（错误码: {code}）"),
        None => format!("{operation}: {message}"),
    }
}

/// 按业务码构造 API 错误：只有登记过的云侧临时故障才带可重试标记。
///
/// 显示文案与 `ClientErrorDetail::Api` 完全一致；是否真的重试由调用点决定
/// （例如创建上传即使返回临时故障也不能就地重试）。
pub(super) fn api_error(message: String, code: Option<&str>) -> ClientError {
    let message = crate::error::ApiError::new(message, code);
    if code.is_some_and(is_retryable_code) {
        ClientError::new(crate::ClientErrorDetail::ApiTransient(message))
    } else {
        ClientError::new(crate::ClientErrorDetail::Api(message))
    }
}

pub(super) fn json_api_error(operation: &str, response: &Value, fallback: &str) -> ClientError {
    let code = response["code"].as_str().unwrap_or("未返回");
    let message = format_api_error(
        operation,
        response["message"].as_str().unwrap_or(fallback),
        Some(code),
    );
    api_error(message, response["code"].as_str())
}

pub(super) fn require_success(response: BaseResp, fallback: &str) -> Result<(), ClientError> {
    if !response.success {
        let BaseResp { code, message, .. } = response;
        return Err(api_error(
            message.unwrap_or_else(|| fallback.to_owned()),
            code.as_deref(),
        ));
    }
    Ok(())
}
