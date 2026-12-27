use super::client::PersonalClient;
use crate::client::api::response::require_success;
use crate::error::ClientError;
use crate::execution::{Event, Receipt, Step};
use crate::{models::list::PersonalEntry, protocol};

impl PersonalClient<'_> {
    pub(crate) async fn create_directory(
        &self,
        parent_id: &str,
        name: &str,
    ) -> Result<(), ClientError> {
        self.http_client.execution.emit(Event::Intent(Step::Mkdir {
            parent: parent_id.into(),
            name: name.into(),
        }))?;
        let response: crate::models::upload::PersonalUploadResp = self
            .request(
                protocol::CREATE_FILE,
                &serde_json::json!({
                    "parentFileId": parent_id, "name": name, "description": "", "type": protocol::FILE_TYPE_FOLDER
                }),
            )
            .await.map_err(ClientError::uncertain)?;
        require_success(response.base, "创建目录失败")?;
        let receipt = response
            .data
            .and_then(|data| data.file_id)
            .filter(|id| protocol::is_non_root_file_id(id))
            .map_or(Receipt::Done, Receipt::Object);
        self.http_client.execution.emit(Event::Receipt(receipt))
    }

    pub(crate) async fn rename(
        &self,
        file_id: &str,
        name: &str,
    ) -> Result<Option<PersonalEntry>, ClientError> {
        self.http_client
            .execution
            .emit(Event::Intent(Step::Rename {
                id: file_id.into(),
                name: name.into(),
            }))?;
        #[derive(serde::Deserialize)]
        struct UpdateResponse {
            #[serde(flatten)]
            base: crate::models::common::BaseResp,
            data: Option<PersonalEntry>,
        }
        let response: UpdateResponse = self
            .request(
                protocol::UPDATE_FILE,
                &serde_json::json!({ "fileId": file_id, "name": name, "description": "" }),
            )
            .await
            .map_err(ClientError::uncertain)?;
        require_success(response.base, "重命名失败")?;
        self.http_client
            .execution
            .emit(Event::Receipt(Receipt::Done))?;
        Ok(response.data)
    }

    pub(crate) async fn trash(&self, file_id: &str) -> Result<(), ClientError> {
        self.run_batch(
            protocol::BATCH_TRASH,
            &[file_id.to_owned()],
            None,
            crate::execution::BatchOperation::Remove,
        )
        .await
    }

    pub(crate) async fn move_files(
        &self,
        file_ids: &[String],
        target_id: &str,
    ) -> Result<(), ClientError> {
        self.run_batch(
            protocol::BATCH_MOVE,
            file_ids,
            Some(target_id),
            crate::execution::BatchOperation::Move,
        )
        .await
    }

    pub(crate) async fn copy_files(
        &self,
        file_ids: &[String],
        target_id: &str,
    ) -> Result<(), ClientError> {
        self.run_batch(
            protocol::BATCH_COPY,
            file_ids,
            Some(target_id),
            crate::execution::BatchOperation::Copy,
        )
        .await
    }
}
