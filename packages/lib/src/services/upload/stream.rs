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
) -> Result<(), ClientError> {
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
        let created = personal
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
            upload_parts(UploadPartsParams {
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
        }
        Ok(())
    }
    .await;
    complete_progress(pb.as_ref(), result.is_ok());
    result
}
