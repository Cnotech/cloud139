use super::PersonalDrive;
use crate::error::ClientError;
use crate::services::sync::plan::{SyncOutcome, SyncPlan, SyncPlanOptions, SyncRequest};

impl PersonalDrive<'_> {
    /// 扫描并按请求执行同步。部分操作失败时，结果中的失败数可能大于零。
    ///
    /// 等价于 `self.plan_sync(request).await?.execute().await`。一站式和分阶段调用示例见 [`crate::sync`]。
    pub async fn sync(self, request: SyncRequest) -> Result<SyncOutcome, ClientError> {
        self.plan_sync(request).await?.execute().await
    }

    /// 生成可预览的同步计划，执行时使用此客户端的传输连接和进度工厂。
    ///
    /// 用 [`SyncPlan::preview_report`] 展示计划，确认后调用 [`SyncPlan::execute`]。示例见 [`crate::sync`]。
    pub async fn plan_sync(self, request: SyncRequest) -> Result<SyncPlan, ClientError> {
        self.plan_sync_with_options(request, SyncPlanOptions::default())
            .await
    }

    /// 生成同步计划，可在执行结果中记录文件路径明细。
    pub async fn plan_sync_with_options(
        self,
        request: SyncRequest,
        options: SyncPlanOptions,
    ) -> Result<SyncPlan, ClientError> {
        request
            .plan(
                (*self.client.config).clone(),
                self.client.http.clone(),
                options,
                self.client.progress.clone(),
            )
            .await
    }
}
