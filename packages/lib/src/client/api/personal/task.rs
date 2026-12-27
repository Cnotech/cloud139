//! 批量写入只提交一次。任务查询可以重试，任务结束后还要核对每个源条目。
use super::client::PersonalClient;
use crate::client::api::response::{
    format_api_error, is_mutation_successful, is_response_successful, json_api_error,
};
use crate::error::{ApiError, ClientError};
use crate::execution::{BatchItem, Event, Receipt, Step};
use crate::protocol;
use crate::utils::retry::with_client_retries;
use serde_json::{Value, json};
use std::{collections::HashSet, io, time::Duration};
use tokio::time::{sleep, timeout};

const TASK_TIMEOUT: Duration = Duration::from_secs(120);
const SUCCESS_CODE: &str = "0000";

impl PersonalClient<'_> {
    pub(super) async fn run_batch(
        &self,
        endpoint: &'static str,
        ids: &[String],
        target: Option<&str>,
        operation: crate::execution::BatchOperation,
    ) -> Result<(), ClientError> {
        let mut body = json!({"fileIds": ids});
        if let Some(target) = target {
            body["toParentFileId"] = json!(target);
        }
        self.http_client.execution.emit(Event::Intent(Step::Batch {
            operation,
            sources: ids.to_vec(),
            target: target.map(str::to_owned),
        }))?;
        let operation = operation.label();
        let response: Value = self
            .request(endpoint, &body)
            .await
            .map_err(ClientError::uncertain)?;
        if !is_response_successful(&response) {
            return Err(json_api_error(
                &format!("{operation}失败"),
                &response,
                "可能部分完成，请检查云端状态",
            ));
        }
        if !is_mutation_successful(&response) {
            return Err(ClientError::api(format!(
                "{operation}存在失败条目，请检查云端状态"
            )));
        }
        let task_id = response["data"]["taskId"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                ClientError::new(crate::ClientErrorDetail::OutcomeUnknown(format!(
                    "{operation}响应缺少任务 ID，无法确认结果，请检查云端状态"
                )))
            })?;

        self.http_client
            .execution
            .emit(Event::Receipt(Receipt::Batch(task_id.into())))?;
        let managed = self.http_client.execution.managed();
        let results = self
            .poll_batch(task_id, ids, operation, managed)
            .await
            .map_err(ClientError::uncertain)?;
        if managed {
            let success = results.iter().all(|item| *item == BatchItem::Done);
            let unknown = results.contains(&BatchItem::Unknown);
            self.http_client
                .execution
                .emit(Event::Receipt(Receipt::BatchResults(results)))?;
            if !success {
                let error = ClientError::api("批量操作未全部确认成功".into());
                return Err(if unknown { error.uncertain() } else { error });
            }
        }
        Ok(())
    }

    pub(crate) async fn poll_batch(
        &self,
        task_id: &str,
        ids: &[String],
        operation: &str,
        per_item: bool,
    ) -> Result<Vec<BatchItem>, ClientError> {
        timeout(
            TASK_TIMEOUT,
            self.wait_for_batch(task_id, ids, operation, per_item),
        )
        .await
        .map_err(|error| {
            ClientError::new(crate::ClientErrorDetail::Io(io::Error::new(
                io::ErrorKind::TimedOut,
                error,
            )))
            .context(format!(
                "等待{operation}任务超时，请检查云端状态，避免重复提交"
            ))
        })?
    }

    async fn wait_for_batch(
        &self,
        task_id: &str,
        ids: &[String],
        operation: &str,
        per_item: bool,
    ) -> Result<Vec<BatchItem>, ClientError> {
        let query = json!({"taskId": task_id});
        let mut delay = Duration::from_millis(100);
        loop {
            sleep(delay).await;
            let response = with_client_retries(2, 1, || async {
                let response: Value = self.request(protocol::GET_TASK, &query).await?;
                if !is_response_successful(&response) {
                    return Err(json_api_error(
                        "查询任务失败",
                        &response,
                        "服务端未返回任务状态",
                    ));
                }
                Ok(response)
            })
            .await
            .map_err(|err| {
                err.context(format!(
                    "无法确认{operation}结果，请检查云端状态，避免重复提交"
                ))
            })?;
            let data = &response["data"];
            if per_item {
                if let Some(results) = batch_items(data, task_id, ids) {
                    return Ok(results);
                }
            } else if batch_finished(data, task_id, ids, operation)? {
                return Ok(vec![BatchItem::Done; ids.len()]);
            }
            delay = (delay * 2).min(Duration::from_secs(2));
        }
    }
}

fn batch_items(data: &Value, task_id: &str, ids: &[String]) -> Option<Vec<BatchItem>> {
    let info = &data["taskInfo"];
    if info["taskId"] == task_id && info["status"] == "Running" {
        return None;
    }
    let status = info["status"].as_str();
    let known = info["taskId"] == task_id
        && matches!(status, Some("Succeed" | "Failed" | "PartialSucceed"));
    let items = data["batchFileResults"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let results = ids
        .iter()
        .map(|id| {
            if !known {
                return BatchItem::Unknown;
            }
            let mut matches = items.iter().filter(|item| item["fileId"] == id.as_str());
            let Some(item) = matches.next() else {
                return BatchItem::Unknown;
            };
            if matches.next().is_some() {
                return BatchItem::Unknown;
            }
            match item["errCode"].as_str() {
                Some(SUCCESS_CODE)
                    if item["success"] != false
                        && status != Some("Failed")
                        && !(status == Some("Succeed")
                            && info["code"]
                                .as_str()
                                .is_some_and(|code| code != SUCCESS_CODE)) =>
                {
                    BatchItem::Done
                }
                Some(code)
                    if code != SUCCESS_CODE
                        && item["success"] != true
                        && status != Some("Succeed") =>
                {
                    BatchItem::Failed
                }
                _ => BatchItem::Unknown,
            }
        })
        .collect();
    Some(results)
}

fn batch_finished(
    data: &Value,
    task_id: &str,
    ids: &[String],
    operation: &str,
) -> Result<bool, ClientError> {
    let info = &data["taskInfo"];
    if info["taskId"] != task_id {
        return Err(ClientError::api(format!(
            "{operation}任务 ID 不匹配，无法确认结果"
        )));
    }
    // Running 时进度可能已到 100%，条目也可能暂时都显示 0000。
    let failure = match info["status"].as_str() {
        Some("Running") => return Ok(false),
        Some("Succeed") => None,
        Some("Failed") => Some("失败"),
        Some("PartialSucceed") => Some("部分成功"),
        _ => {
            return Err(ClientError::api(format!(
                "{operation}任务状态未知，请检查云端状态"
            )));
        }
    };
    let items = data["batchFileResults"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let failed_item = items.iter().find(|item| {
        item["errCode"]
            .as_str()
            .is_some_and(|code| code != SUCCESS_CODE)
            || item["success"] == false
    });
    let task_code = info["code"].as_str().filter(|code| *code != SUCCESS_CODE);
    if failure.is_some() || failed_item.is_some() || task_code.is_some() {
        let code = failed_item
            .and_then(|item| item["errCode"].as_str())
            .filter(|code| *code != SUCCESS_CODE)
            .or(task_code);
        let message = failed_item
            .and_then(|item| item["message"].as_str())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| info["message"].as_str().filter(|s| !s.trim().is_empty()))
            .unwrap_or("请检查云端条目");
        let label = format!("{operation}{}", failure.unwrap_or("未全部成功"));
        let mut detail = format_api_error(&label, message, code);
        if info["status"] == "PartialSucceed" {
            detail.push_str("。请核对已完成的条目，避免重复提交");
        }
        return Err(ClientError::new(crate::ClientErrorDetail::Api(
            ApiError::new(detail, code),
        )));
    }

    // 移动和回收等操作没有 rstFile，按源 ID 核对，不能依赖返回顺序。
    let mut pending: HashSet<_> = ids.iter().map(String::as_str).collect();
    if items.len() != ids.len()
        || !items.iter().all(|item| {
            item["errCode"] == SUCCESS_CODE
                && item["fileId"].as_str().is_some_and(|id| pending.remove(id))
        })
    {
        return Err(ClientError::api(format!(
            "{operation}任务返回的条目结果不完整或不匹配，请检查云端状态"
        )));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_matching_complete_task_results_confirm_success() {
        let ids = ["a".to_owned(), "b".to_owned()];
        let a = json!({"fileId":"a","errCode":"0000"});
        let b = json!({"fileId":"b","errCode":"0000"});
        let mut data = json!({
            "taskInfo":{"taskId":"t","status":"Succeed"},
            "batchFileResults":[b,a]
        });
        let check = |data: &Value| batch_finished(data, "t", &ids, "复制");
        assert!(check(&data).unwrap());
        for results in [
            Value::Null,
            json!([a]),
            json!([a, a]),
            json!([a, b, b]),
            json!([a,{"fileId":"z","errCode":"0000"}]),
            json!([a,{"fileId":"b"}]),
            json!([a,{"fileId":"b","errCode":"0000","success":false}]),
            json!([a,{"fileId":"b","errCode":"04000002"}]),
        ] {
            data["batchFileResults"] = results;
            assert!(check(&data).is_err(), "{data}");
        }
        data["batchFileResults"] = json!([a, b]);
        for info in [
            json!({"taskId":"other","status":"Succeed"}),
            json!({"taskId":"t","status":"Unknown"}),
            json!({"taskId":"t","status":"Failed"}),
            json!({"taskId":"t","status":"PartialSucceed"}),
            json!({"taskId":"t","status":"Succeed","code":"00010002"}),
        ] {
            data["taskInfo"] = info;
            assert!(check(&data).is_err(), "{data}");
        }
    }

    #[test]
    fn failure_prefers_the_specific_item_error_and_falls_back_to_task_code() {
        let mut data = json!({
            "taskInfo":{"taskId":"t","status":"Failed","code":"00010002"},
            "batchFileResults":[{"fileId":"a","errCode":"04000002","message":"请求参数不合法"}]
        });
        let failure = |data: &Value| batch_finished(data, "t", &["a".into()], "移动").unwrap_err();
        let err = failure(&data);
        assert_eq!(err.api_code(), Some("04000002"));
        assert!(err.to_string().contains("请求参数不合法"));
        data["batchFileResults"] = Value::Null;
        assert_eq!(failure(&data).api_code(), Some("00010002"));
    }
}
