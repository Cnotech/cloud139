use super::{LocalUpload, upload_size};
use crate::client::api::personal::client::{ListingRetry, PersonalClient};
use crate::client::api::personal::transfer::put_upload_part;
use crate::client::api::upload::UploadFile;
use crate::client::http::HttpClientWrapper;
use crate::error::ClientError;
use crate::execution::{Event, Receipt, Step};
use crate::models::upload::{PersonalPartInfo, UploadLayout};
use crate::progress::Progress;
use crate::protocol;
use crate::utils::retry::with_client_retries;
use bytes::Bytes;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, SeekFrom};

/// 上传写步骤的重试：与读请求同口径（最多 4 次重试，退避 2/4/8/16 秒）。
///
/// 只挂在能安全重放的两步上：取分片地址与分片 PUT；完成上传的结果不确定时另有只读复核。
/// 创建上传不重试（每次都会新建文件条目），改名+回收不重试（多步状态迁移）。
const UPLOAD_RETRIES: u32 = 4;
const UPLOAD_BACKOFF_SECS: u64 = 2;
/// 分片 PUT 只重试 1 次：一次分片传输停滞要等满一个 90 秒空闲窗口，
/// 路径真的断了时多重试会把单对象的等待成倍放大；下一轮同步仍是兜底。
const UPLOAD_PART_RETRIES: u32 = 1;

#[derive(Debug)]
pub(in crate::services) struct UploadReceipt {
    pub(in crate::services) name: Option<String>,
    pub(in crate::services) id: String,
    pub(in crate::services) size: u64,
    pub(in crate::services) sha256: String,
}

pub(in crate::services) async fn transfer_to_parent(
    personal: &PersonalClient<'_>,
    source: LocalUpload<'_>,
    parent_file_id: &str,
    file_name: &str,
    file_size: i64,
    pb: Option<Progress>,
) -> Result<UploadReceipt, ClientError> {
    if file_size < 0 {
        return Err(ClientError::new(crate::ClientErrorDetail::InvalidFilePath));
    }
    let local_path = source.path;
    let file_size = upload_size(local_path).await?;
    if let Some(pb) = &pb {
        pb.set_length(file_size as u64);
    }
    let layout = UploadLayout::new(file_size, personal.upload_part_size(file_size))?;
    let content_hash = if let Some(cache) = source.versions {
        let version = cache.read(local_path).await?;
        if upload_size(local_path).await? != file_size {
            return Err(ClientError::new(crate::ClientErrorDetail::EntryChanged(
                "上传来源大小已变化".into(),
            )));
        }
        hex::encode(version.sha256())
    } else {
        crate::debug!("开始计算文件 SHA-256");
        let path = local_path.to_owned();
        tokio::task::spawn_blocking(move || crate::utils::crypto::calc_file_sha256(path))
            .await
            .map_err(|error| ClientError::background(error).context("计算文件哈希失败"))??
    };
    personal
        .http_client
        .execution
        .emit(Event::Intent(Step::Upload {
            parent: parent_file_id.into(),
            name: file_name.into(),
            size: file_size as u64,
            sha256: content_hash.clone(),
        }))?;
    let response = personal
        .create_upload(UploadFile {
            local_path,
            file_name,
            layout,
            parent_file_id,
            content_hash: &content_hash,
        })
        .await?;
    let receipt = UploadReceipt {
        name: response.name,
        id: response.file_id,
        size: file_size as u64,
        sha256: content_hash,
    };
    personal
        .http_client
        .execution
        .emit(Event::Receipt(Receipt::Upload {
            id: receipt.id.clone(),
            completed: response.pending.is_none(),
        }))?;
    if let Some(pending) = response.pending {
        crate::debug!("开始上传分片");
        if let Some(pb) = &pb {
            pb.start();
        }
        upload_parts(UploadPartsParams {
            personal,
            source: UploadSource::Path(local_path),
            parent_file_id,
            upload_id: &pending.upload_id,
            file_id: &receipt.id,
            layout,
            content_hash: &receipt.sha256,
            initial_parts: &pending.parts,
            pb,
        })
        .await?;
    } else {
        crate::debug!("服务端确认秒传或创建空文件");
    }
    Ok(receipt)
}

pub(super) enum UploadSource<'a> {
    Path(&'a Path),
    Stream(&'a mut (dyn AsyncRead + Send + Unpin)),
}

enum OpenSource<'a> {
    File(tokio::fs::File),
    Stream(&'a mut (dyn AsyncRead + Send + Unpin)),
}

enum PartSource<'a> {
    File(&'a tokio::fs::File),
    Buffered(Bytes),
}

impl PartSource<'_> {
    // 可定位文件每次按偏移重读，顺序流只保留当前分片以供重试。
    async fn reader(&self, offset: u64) -> Result<Box<dyn AsyncRead + Send + Unpin>, ClientError> {
        match self {
            Self::File(file) => {
                let mut part = file.try_clone().await?;
                part.seek(SeekFrom::Start(offset)).await?;
                Ok(Box::new(part))
            }
            Self::Buffered(data) => Ok(Box::new(std::io::Cursor::new(data.clone()))),
        }
    }
}

pub(super) struct UploadPartsParams<'a> {
    pub(super) personal: &'a PersonalClient<'a>,
    pub(super) source: UploadSource<'a>,
    /// 父目录 ID：完成上传结果不确定时，用于只读复核文件是否已提交。
    pub(super) parent_file_id: &'a str,
    pub(super) upload_id: &'a str,
    pub(super) file_id: &'a str,
    pub(super) layout: UploadLayout,
    pub(super) content_hash: &'a str,
    pub(super) initial_parts: &'a [PersonalPartInfo],
    pub(super) pb: Option<Progress>,
}

pub(super) async fn upload_parts(params: UploadPartsParams<'_>) -> Result<(), ClientError> {
    let personal = params.personal;
    let parent_file_id = params.parent_file_id;
    let upload_id = params.upload_id;
    let file_id = params.file_id;
    let layout = params.layout;
    let file_size = layout.file_size();
    let content_hash = params.content_hash;
    let mut hasher = Sha256::new();
    let mut source = match params.source {
        UploadSource::Path(local_path) => {
            let source = tokio::fs::File::open(local_path).await?;
            if source.metadata().await?.len() < file_size as u64 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "本地文件在上传前被截断",
                )
                .into());
            }
            OpenSource::File(source)
        }
        UploadSource::Stream(reader) => OpenSource::Stream(reader),
    };
    let part_count = layout.part_count();

    for batch_start in (0..part_count).step_by(protocol::UPLOAD_PARTS_PER_REQUEST as usize) {
        let batch_end = (batch_start + protocol::UPLOAD_PARTS_PER_REQUEST).min(part_count);
        let upload_urls = if batch_start == 0 {
            params
                .initial_parts
                .iter()
                .map(|part| (part.part_number, part.upload_url.clone()))
                .collect()
        } else {
            // 签名地址会过期：每次重试都重新取这一批的地址。
            with_client_retries(UPLOAD_RETRIES, UPLOAD_BACKOFF_SECS, || async {
                personal
                    .upload_urls(file_id, upload_id, batch_start..batch_end, layout)
                    .await
            })
            .await?
        };
        for i in batch_start..batch_end {
            personal.http_client.execution.emit(Event::Check)?;
            let (offset, read_size) = layout.part_offset_and_size(i);
            let part_number = (i + 1) as i32;
            crate::debug!("正在上传分片 part={}/{}", part_number, part_count);
            // 同一个 uploadId + 分片号重传即覆盖同一片；每次尝试重新定位到分片起点，
            // 进度回到该分片起始字节，避免失败重试把字节数重复累加。
            let part = match &mut source {
                OpenSource::File(file) => PartSource::File(file),
                OpenSource::Stream(reader) => {
                    let mut data = vec![0; read_size as usize];
                    reader.read_exact(&mut data).await?;
                    hasher.update(&data);
                    if i + 1 == part_count {
                        if reader.read(&mut [0]).await? != 0 {
                            return Err(crate::error::invalid("上传流超过声明的大小"));
                        }
                        if hex::encode(hasher.finalize_reset()) != content_hash {
                            return Err(crate::error::invalid("上传流与声明的 SHA-256 不符"));
                        }
                    }
                    PartSource::Buffered(data.into())
                }
            };
            let part = &part;
            let upload_urls = &upload_urls;
            with_client_retries(UPLOAD_PART_RETRIES, UPLOAD_BACKOFF_SECS, || {
                let pb = params.pb.clone();
                async move {
                    if let Some(pb) = &pb {
                        pb.set_position(offset as u64);
                    }
                    let part = part.reader(offset as u64).await?;
                    upload_part(
                        personal.http_client,
                        upload_urls,
                        part_number,
                        part,
                        read_size as u64,
                        pb.clone(),
                    )
                    .await
                }
            })
            .await?;
            if let Some(pb) = &params.pb {
                pb.confirm(read_size as u64);
            }
        }
    }

    // 完成上传用同一 fileId + uploadId + 内容哈希提交。重放本身是幂等的，
    // 但服务端没有把这个语义写进契约：重试用尽后先只读复核文件是否已提交，
    // 确认已提交就按成功继续，确认不了才按失败报告（下一轮同步重传）。
    personal
        .http_client
        .execution
        .emit(Event::Intent(Step::CompleteUpload {
            parent: parent_file_id.into(),
            id: file_id.into(),
            size: file_size as u64,
            sha256: content_hash.into(),
        }))?;
    let retries = if personal.http_client.execution.managed() {
        0
    } else {
        UPLOAD_RETRIES
    };
    let completed = with_client_retries(retries, UPLOAD_BACKOFF_SECS, || async {
        personal
            .complete_upload(file_id, upload_id, content_hash)
            .await
    })
    .await;
    match completed {
        Ok(()) => personal
            .http_client
            .execution
            .emit(Event::Receipt(Receipt::Done)),
        Err(error) => {
            // 业务码明确拒绝说明服务端没有提交，不需要复核；其它失败（网络、超时、
            // 重放后的会话不存在等）结果不确定，先只读复核再决定。
            let rejected =
                error.retries() == 0 && matches!(error.detail(), crate::ClientErrorDetail::Api(_));
            let confirmed = !rejected
                && confirm_completed_upload(
                    personal,
                    parent_file_id,
                    file_id,
                    file_size,
                    content_hash,
                )
                .await;
            if confirmed {
                crate::warn!("完成上传结果不确定，只读复核确认已提交 file_id={file_id}");
                personal
                    .http_client
                    .execution
                    .emit(Event::Receipt(Receipt::Done))
            } else {
                Err(if rejected { error } else { error.uncertain() })
            }
        }
    }
}

/// 完成上传结果不确定时，按同一 fileId 只读复核父目录：
/// 文件 ID、类型、大小和内容哈希都一致才算已提交。
///
/// 完成前云端不会列出该条目，完成后才带大小和内容哈希，所以四项都对上足以证明提交成功。
/// 复核本身失败（网络、列表错误）或服务端没给可比哈希时，一律不确认。
async fn confirm_completed_upload(
    personal: &PersonalClient<'_>,
    parent_file_id: &str,
    file_id: &str,
    file_size: i64,
    content_hash: &str,
) -> bool {
    let listing = personal.with_listing_retry(ListingRetry::DIRECTORY);
    let Ok(items) = listing.list_files(parent_file_id).await else {
        return false;
    };
    items.iter().any(|item| {
        item.file_id.as_deref() == Some(file_id)
            && !item.is_folder()
            && item.size == Some(file_size)
            && item
                .content_sha256()
                .is_some_and(|hash| hash.eq_ignore_ascii_case(content_hash))
    })
}

async fn upload_part(
    client: &HttpClientWrapper,
    upload_urls: &HashMap<i32, String>,
    part_number: i32,
    reader: impl AsyncRead + Send + Unpin + 'static,
    size: u64,
    pb: Option<Progress>,
) -> Result<(), ClientError> {
    let upload_url = upload_urls
        .get(&part_number)
        .ok_or_else(|| ClientError::api(format!("找不到分片 {part_number} 的上传 URL")))?;
    let stream = futures_util::stream::try_unfold(
        (reader, size, pb),
        |(mut reader, remaining, pb)| async move {
            if remaining == 0 {
                return Ok::<_, std::io::Error>(None);
            }
            let mut chunk = vec![0; remaining.min(64 * 1024) as usize];
            reader.read_exact(&mut chunk).await?;
            let read = chunk.len() as u64;
            if let Some(pb) = &pb {
                pb.inc(read);
            }
            Ok(Some((chunk, (reader, remaining - read, pb))))
        },
    );
    put_upload_part(client, upload_url, part_number, size, stream).await
}

#[cfg(test)]
#[path = "../../tests/upload_parts_test.rs"]
mod tests;
