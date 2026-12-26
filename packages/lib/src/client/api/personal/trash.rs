use super::client::PersonalClient;
use crate::client::api::response::require_success;
use crate::error::ClientError;
use crate::models::trash::{TrashListData, TrashListResp};
use crate::protocol;
use serde_json::json;

impl PersonalClient<'_> {
    pub(crate) async fn trash_page(
        &self,
        cursor: Option<&str>,
        page_size: i32,
    ) -> Result<TrashListData, ClientError> {
        let response: TrashListResp = self
            .request(
                protocol::LIST_TRASH,
                &json!({"pageInfo": {"pageCursor": cursor, "pageSize": page_size}}),
            )
            .await?;
        require_success(response.base, "获取回收站列表失败")?;
        let mut data = response
            .data
            .ok_or_else(|| ClientError::api("回收站列表缺少数据".into()))?;
        data.next_page_cursor = data.next_page_cursor.filter(|s| !s.is_empty());
        if cursor.is_some() && data.next_page_cursor.as_deref() == cursor {
            return Err(ClientError::api("回收站分页游标重复".into()));
        }
        Ok(data)
    }

    pub(crate) async fn restore_from_trash(&self, ids: &[String]) -> Result<(), ClientError> {
        self.run_batch(
            protocol::BATCH_RESTORE,
            ids,
            None,
            crate::execution::BatchOperation::Restore,
        )
        .await
    }

    pub(crate) async fn purge_from_trash(&self, ids: &[String]) -> Result<(), ClientError> {
        self.run_batch(
            protocol::BATCH_DELETE,
            ids,
            None,
            crate::execution::BatchOperation::Purge,
        )
        .await
    }
}
