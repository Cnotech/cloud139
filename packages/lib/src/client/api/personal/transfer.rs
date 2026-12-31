use super::client::PersonalClient;
use super::content::{open_response, range_header};
use crate::client::api::response::format_api_error;
use crate::client::http::{HttpClientWrapper, RequestTrace, insert_static_headers};
use crate::error::ClientError;
use crate::models::download::DownloadUrlResp;
use crate::models::stream::{ByteRange, OpenedFile};
use crate::protocol;
use futures_util::{Stream, StreamExt};
use reqwest::{
    Body, Response, StatusCode,
    header::{CONTENT_LENGTH, HeaderMap, HeaderValue},
};
use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::{error::Elapsed, timeout};

const UPLOAD_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Default)]
struct UploadActivity {
    changed: Notify,
    body_bytes: AtomicU64,
}

impl UploadActivity {
    fn on_body_chunk(&self, bytes: u64) -> u64 {
        let total = self.body_bytes.fetch_add(bytes, Ordering::Relaxed) + bytes;
        self.changed.notify_one();
        total
    }

    fn timeout_error(&self, part_number: i32, size: u64) -> ClientError {
        let body_bytes = self.body_bytes.load(Ordering::Relaxed);
        let (phase, detail) = if body_bytes < size {
            (
                "sending_body",
                "请求体未全部交给 HTTP 客户端，未出现新的请求体字节",
            )
        } else {
            (
                "awaiting_response",
                "请求体已全部交给 HTTP 客户端，尚未收到分片响应",
            )
        };
        // 交给 HTTP 客户端的字节不等于已经上网或已被云端确认。
        let idle_seconds = UPLOAD_IDLE_TIMEOUT.as_secs();
        crate::debug!(
            "分片传输停滞 event=upload_part_idle_timeout part_number={part_number} phase={phase} idle_seconds={idle_seconds} body_bytes={body_bytes} part_bytes={size}"
        );
        ClientError::new(crate::ClientErrorDetail::TransferStalled(format!(
            "分片 {part_number} 上传超时：{detail} phase={phase} idle_seconds={idle_seconds} body_bytes={body_bytes} part_bytes={size}"
        )))
    }
}

pub(crate) struct DownloadLink<'a> {
    client: &'a HttpClientWrapper,
    url: String,
    pub(crate) sha256: Option<String>,
    pub(crate) name: Option<String>,
}

impl<'a> DownloadLink<'a> {
    pub(crate) fn shared(
        client: &'a HttpClientWrapper,
        url: String,
        sha256: Option<String>,
    ) -> Self {
        Self {
            client,
            url,
            sha256,
            name: None,
        }
    }
    pub(crate) fn execution(&self) -> &crate::execution::Execution {
        &self.client.execution
    }

    pub(crate) fn into_url(self) -> String {
        self.url
    }

    pub(crate) async fn open(
        &self,
        range: Option<ByteRange>,
        listed_size: Option<u64>,
    ) -> Result<OpenedFile, ClientError> {
        // 要求原始字节，确保区间与文件偏移量一致。
        let mut request = self
            .client
            .client
            .get(&self.url)
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        if let Some(range) = range {
            request = request.header(reqwest::header::RANGE, range_header(range));
        }
        let request = request.build().map_err(ClientError::http)?;
        let trace = RequestTrace::start("GET", "cdn_download");
        let response = match self.client.client.execute(request).await {
            Ok(response) => response,
            Err(error) => {
                let result = Err(error.without_url());
                trace.finish(None, &result);
                return result.map_err(ClientError::http);
            }
        };
        let status = response.status();
        let result = open_response(response, range, listed_size);
        trace.record(
            Some(status),
            if result.is_ok() {
                "ok"
            } else if status.is_success() {
                "unexpected_response"
            } else {
                "http_error"
            },
        );
        result
    }
}

impl PersonalClient<'_> {
    pub(crate) async fn download_link(
        &self,
        file_id: &str,
    ) -> Result<DownloadLink<'_>, ClientError> {
        let response: DownloadUrlResp = self
            .request(
                protocol::DOWNLOAD_URL,
                &serde_json::json!({ "fileId": file_id }),
            )
            .await?;
        if !response.base.success {
            return Err(ClientError::new(crate::ClientErrorDetail::Api(
                crate::error::ApiError::new(
                    format_api_error(
                        "获取下载链接失败",
                        response.base.message.as_deref().unwrap_or("未知错误"),
                        response.base.code.as_deref(),
                    ),
                    response.base.code.as_deref(),
                ),
            )));
        }
        let data = response.data.ok_or_else(|| {
            ClientError::new(crate::ClientErrorDetail::Api(
                "获取下载链接失败: 无数据".into(),
            ))
        })?;
        let url = data
            .cdn_url
            .filter(|url| !url.is_empty())
            .or_else(|| data.url.filter(|url| !url.is_empty()))
            .ok_or_else(|| {
                ClientError::new(crate::ClientErrorDetail::Api(
                    "获取下载链接失败: URL为空".into(),
                ))
            })?;
        Ok(DownloadLink {
            client: self.http_client,
            url,
            name: data.file_name,
            sha256: None,
        })
    }
}

fn build_upload_part_headers(size: u64) -> HeaderMap {
    let mut headers = HeaderMap::new();
    insert_static_headers(&mut headers, protocol::UPLOAD_PART_HEADERS);
    headers.insert(CONTENT_LENGTH, HeaderValue::from(size));
    headers
}

pub(crate) async fn put_upload_part(
    client: &HttpClientWrapper,
    url: &str,
    part_number: i32,
    size: u64,
    stream: impl Stream<Item = Result<Vec<u8>, io::Error>> + Send + 'static,
) -> Result<(), ClientError> {
    let activity = Arc::new(UploadActivity::default());
    let stream_activity = Arc::clone(&activity);
    let stream = stream.inspect(move |chunk| {
        if let Ok(bytes) = chunk
            && !bytes.is_empty()
        {
            let body_bytes = stream_activity.on_body_chunk(bytes.len() as u64);
            if body_bytes == size {
                crate::debug!(
                    "分片请求体已交给 HTTP 客户端 event=upload_part_body_ready part_number={part_number} body_bytes={body_bytes} part_bytes={size}"
                );
            }
        }
    });
    let request = client
        .upload_parts
        .put(url)
        .headers(build_upload_part_headers(size))
        .body(Body::wrap_stream(stream))
        .build()
        .map_err(ClientError::http)?;
    let trace = RequestTrace::start("PUT", "cdn_upload_part");
    // 分片的空闲计时器独立于 reqwest 的连接超时和调用方的总时限。
    let response =
        match with_upload_idle_timeout(client.upload_parts.execute(request), &activity.changed)
            .await
        {
            Ok(result) => result,
            Err(_) => {
                trace.record(None, "timeout");
                return Err(activity.timeout_error(part_number, size));
            }
        };

    let status = response.as_ref().ok().map(Response::status);
    if let Some(status) = status.filter(|status| *status != StatusCode::OK) {
        trace.record(Some(status), "http_error");
        return Err(ClientError::new(crate::ClientErrorDetail::Api(
            crate::error::ApiError::status(
                format!("分片 {part_number} 上传失败: HTTP {}", status.as_u16()),
                status.as_u16(),
            ),
        )));
    }
    trace.finish(status, &response);
    response.map_err(ClientError::http)?;
    Ok(())
}

async fn with_upload_idle_timeout<T>(
    request: impl Future<Output = T>,
    activity: &Notify,
) -> Result<T, Elapsed> {
    tokio::select! {
        biased;
        response = request => Ok(response),
        expired = async {
            loop {
                timeout(UPLOAD_IDLE_TIMEOUT, activity.notified()).await?;
            }
        } => expired,
    }
}

#[cfg(test)]
impl DownloadLink<'_> {
    pub(crate) fn from_url_for_test<'a>(
        client: &'a HttpClientWrapper,
        url: &str,
    ) -> DownloadLink<'a> {
        DownloadLink {
            client,
            url: url.to_owned(),
            sha256: None,
            name: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::pending;
    use tokio::time::{Instant, sleep};

    #[tokio::test(start_paused = true)]
    async fn upload_can_take_longer_than_the_idle_timeout_with_progress() {
        let activity = UploadActivity::default();
        let start = Instant::now();
        let request = async {
            sleep(Duration::from_secs(60)).await;
            activity.on_body_chunk(5);
            sleep(Duration::from_secs(60)).await;
        };

        with_upload_idle_timeout(request, &activity.changed)
            .await
            .unwrap();
        assert_eq!(start.elapsed(), Duration::from_secs(120));
    }

    #[tokio::test(start_paused = true)]
    async fn upload_timeout_distinguishes_incomplete_body_from_waiting_for_response() {
        for (bytes, phase) in [(7, "sending_body"), (10, "awaiting_response")] {
            let activity = UploadActivity::default();
            let start = Instant::now();
            let request = async {
                sleep(Duration::from_secs(40)).await;
                activity.on_body_chunk(bytes);
                pending::<()>().await;
            };

            assert!(
                with_upload_idle_timeout(request, &activity.changed)
                    .await
                    .is_err()
            );
            assert_eq!(start.elapsed(), Duration::from_secs(130));

            let error = activity.timeout_error(2, 10);
            assert!(matches!(
                error,
                ClientError {
                    detail: crate::ClientErrorDetail::TransferStalled(_),
                    ..
                }
            ));
            let message = error.to_string();
            assert!(message.contains("分片 2 上传超时"));
            assert!(message.contains(&format!(
                "phase={phase} idle_seconds=90 body_bytes={bytes} part_bytes=10"
            )));
        }
    }
}
