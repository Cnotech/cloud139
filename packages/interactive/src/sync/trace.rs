//! 同步阶段仅影响当前任务内的目录请求日志。
use std::future::Future;

#[derive(Clone, Copy)]
pub(crate) enum SyncPhase {
    Scan,
    Execute,
    Confirm,
}

tokio::task_local! { static CONTEXT: &'static str; }

pub(crate) async fn trace_sync<F: Future>(
    phase: SyncPhase,
    upload: bool,
    operation: F,
) -> F::Output {
    let fields = match (phase, upload) {
        (SyncPhase::Scan, true) => " operation=sync phase=scan direction=upload",
        (SyncPhase::Scan, false) => " operation=sync phase=scan direction=download",
        (SyncPhase::Execute, true) => " operation=sync phase=execute direction=upload",
        (SyncPhase::Execute, false) => " operation=sync phase=execute direction=download",
        (SyncPhase::Confirm, true) => " operation=sync phase=confirm direction=upload",
        (SyncPhase::Confirm, false) => " operation=sync phase=confirm direction=download",
    };
    CONTEXT.scope(fields, operation).await
}

/// 为 CLI 文件日志提供当前同步任务的目录请求诊断字段。
pub fn request_log_suffix(message: &str) -> &'static str {
    if message.contains("event=http_request_start ") && message.ends_with(" endpoint=/file/list") {
        CONTEXT.try_with(|value| *value).unwrap_or_default()
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn phase_is_only_attached_to_this_tasks_listing_requests() {
        let line = "event=http_request_start request_id=1 method=POST endpoint=/file/list";
        trace_sync(SyncPhase::Scan, true, async {
            assert_eq!(
                request_log_suffix(line),
                " operation=sync phase=scan direction=upload"
            );
            assert_eq!(
                request_log_suffix("event=http_request_end endpoint=/file/list"),
                ""
            );
            assert_eq!(
                tokio::spawn(async move { request_log_suffix(line) })
                    .await
                    .unwrap(),
                ""
            );
        })
        .await;
        assert_eq!(request_log_suffix(line), "");
    }
}
