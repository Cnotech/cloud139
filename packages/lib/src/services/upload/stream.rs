use super::{
    check_upload_conflicts, dirs,
    transfer::{UploadPartsParams, UploadSource, upload_parts},
};
use crate::{
    client::{
        api::{
            personal::client::{ListingRetry, PersonalClient},
            upload::UploadFile,
        },
        http::HttpClientWrapper,
    },
    config::{Config, personal::PersonalConfig},
    error::{ClientError, invalid},
    execution::{Event, Receipt, Step},
    models::upload::UploadLayout,
    progress::{ProgressFactory, complete_progress},
    services::conflict::ConflictPolicy,
    utils::{crypto::is_sha256_hex, remote_path},
};
use sha2::{Digest, Sha256};
use std::path::Path;
use tokio::io::{AsyncRead, AsyncReadExt};

/// 流式上传完成后的云端回执。保留 ID 可直接读取文件，无需反查路径。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UploadedFile {
    /// 服务端分配的文件标识。
    pub id: String,
    /// 服务端回传有效名称时的完整路径。未确认名称时为 None，不能假定采用了请求名。
    pub path: Option<String>,
}

pub(crate) struct StreamUpload<'a> {
    pub remote: &'a str,
    pub size: u64,
    pub sha256: &'a str,
    pub conflict: ConflictPolicy,
}

pub(crate) async fn upload_stream(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    mut reader: impl AsyncRead + Unpin + Send,
    request: StreamUpload<'_>,
    progress: Option<&ProgressFactory<'_>>,
) -> Result<UploadedFile, ClientError> {
    if request.remote.ends_with('/') || !is_sha256_hex(request.sha256) {
        return Err(invalid("流式上传需要完整文件路径和十六进制 SHA-256"));
    }
    let remote = remote_path::non_root(request.remote)?;
    let (dir, name) = remote
        .rsplit_once('/')
        .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
    let size = i64::try_from(request.size).map_err(|_| invalid("文件过大"))?;
    let hash = request.sha256.to_ascii_lowercase();
    let part_size = match config.custom_upload_part_size {
        0 => 8 * 1024 * 1024,
        value if value > 100 * 1024 * 1024 => return Err(invalid("流式上传分片不能超过 100 MiB")),
        value => value,
    };
    let layout = UploadLayout::new(size, part_size)?;
    if size == 0 && (hash != hex::encode(Sha256::digest([])) || reader.read(&mut [0]).await? != 0) {
        return Err(invalid("空文件的长度或 SHA-256 不符"));
    }
    let personal = PersonalClient::connect(config, client, ListingRetry::DIRECTORY).await?;
    let parent =
        dirs::directory_with_listing(&personal, if dir.is_empty() { "/" } else { dir }).await?;
    let entries = personal.list_files(&parent).await?;
    check_upload_conflicts(
        dir,
        name,
        entries
            .iter()
            .filter(|item| item.name.as_deref() == Some(name))
            .map(|item| item.is_folder()),
        request.conflict,
    )?;
    let pb = progress.and_then(|make| make(name, request.size));
    let result = async {
        client.execution.emit(Event::Intent(Step::Upload {
            parent: parent.clone(),
            name: name.to_owned(),
            size: request.size,
            sha256: hash.clone(),
        }))?;
        let mut created = personal
            .create_upload(UploadFile {
                local_path: Path::new(name),
                file_name: name,
                layout,
                parent_file_id: &parent,
                content_hash: &hash,
            })
            .await?;
        client.execution.emit(Event::Receipt(Receipt::Upload {
            id: created.file_id.clone(),
            completed: created.pending.is_none(),
        }))?;
        if let Some(pending) = created.pending {
            if let Some(pb) = &pb {
                pb.start();
            }
            let completed_name = upload_parts(UploadPartsParams {
                personal: &personal,
                source: UploadSource::Stream(&mut reader),
                parent_file_id: &parent,
                upload_id: &pending.upload_id,
                file_id: &created.file_id,
                layout,
                content_hash: &hash,
                initial_parts: &pending.parts,
                pb: pb.clone(),
            })
            .await?;
            created.name = completed_name.or(created.name);
        }
        let path = created
            .name
            .filter(|name| remote_path::validate_name(name).is_ok())
            .map(|name| remote_path::cloud_child_path(dir, &name));
        Ok(UploadedFile {
            id: created.file_id,
            path,
        })
    }
    .await;
    complete_progress(pb.as_ref(), result.is_ok());
    result
}
