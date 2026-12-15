use super::client::PersonalClient;
use crate::client::api::response::format_api_error;
use crate::client::http::{HttpClientWrapper, RequestTrace, insert_static_headers};
use crate::error::ClientError;
use crate::instance::OpenedFile;
use crate::protocol;
use futures_util::{Stream, StreamExt};
use reqwest::{
    Body, Response, StatusCode,
    header::{CONTENT_LENGTH, HeaderMap, HeaderValue, RANGE},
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
        ClientError::TransferStalled(format!(
            "分片 {part_number} 上传超时：{detail} phase={phase} idle_seconds={idle_seconds} body_bytes={body_bytes} part_bytes={size}"
        ))
    }
}

pub(crate) struct DownloadLink<'a> {
    client: &'a HttpClientWrapper,
    pub(in crate::client::api) url: String,
    pub(crate) name: Option<String>,
}

impl DownloadLink<'_> {
    pub(crate) async fn open(&self) -> Result<DownloadContent, ClientError> {
        // 下载链接带签名，错误中不能包含 URL。
        let request = self
            .client
            .client
            .get(&self.url)
            .build()
            .map_err(reqwest::Error::without_url)?;
        let trace = RequestTrace::start("GET", "cdn_download");
        let response = self.client.client.execute(request).await;
        let status = response.as_ref().ok().map(Response::status);
        let response = response.and_then(Response::error_for_status);
        trace.finish(status, &response);
        let response = response.map_err(reqwest::Error::without_url)?;
        Ok(DownloadContent { response })
    }

    #[cfg(test)]
    pub(crate) fn from_url_for_test<'a>(
        client: &'a HttpClientWrapper,
        url: &str,
    ) -> DownloadLink<'a> {
        DownloadLink {
            client,
            url: url.to_owned(),
            name: None,
        }
    }

    /// 打开下载内容，可按闭区间 `(start, end)` 请求分段（`Range: bytes=start-end`）。
    ///
    /// `listed_size` 是目录列表里的文件大小，仅在响应没有 Content-Length 时
    /// 用作整文件长度兜底。云端忽略 Range 返回 200 时 `partial` 为 `false`，
    /// 由调用方决定如何处理整文件响应。
    pub(crate) async fn open_with_range(
        &self,
        range: Option<(u64, u64)>,
        listed_size: Option<u64>,
    ) -> Result<OpenedFile, ClientError> {
        let mut request = self.client.client.get(&self.url);
        if let Some((start, end)) = range {
            request = request.header(RANGE, range_header_value(start, end)?);
        }
        // 下载链接带签名，错误中不能包含 URL。
        let request = request.build().map_err(reqwest::Error::without_url)?;
        let trace = RequestTrace::start("GET", "cdn_download");
        let response = self.client.client.execute(request).await;
        let status = response.as_ref().ok().map(Response::status);
        let response = response.and_then(Response::error_for_status);
        if let Ok(response) = &response
            && !matches!(
                response.status(),
                StatusCode::OK | StatusCode::PARTIAL_CONTENT
            )
        {
            let status = response.status();
            trace.record(Some(status), "unexpected_status");
            return Err(ClientError::Api(format!(
                "下载内容响应状态异常: HTTP {}",
                status.as_u16()
            )));
        }
        trace.finish(status, &response);
        let response = response.map_err(reqwest::Error::without_url)?;
        let partial = response.status() == StatusCode::PARTIAL_CONTENT;
        let content_length = resolve_content_length(response.content_length(), listed_size, range)
            .ok_or_else(|| ClientError::Api("无法确定下载内容长度".into()))?;
        let body = response.bytes_stream().map(|chunk| {
            chunk
                .map_err(reqwest::Error::without_url)
                .map_err(ClientError::Http)
        });
        Ok(OpenedFile {
            content_length,
            partial,
            body: Box::pin(body),
        })
    }
}

/// 响应头的 Content-Length 优先；缺失时整文件用列表大小、分段用区间长度兜底。
pub(crate) fn resolve_content_length(
    response_len: Option<u64>,
    listed_size: Option<u64>,
    range: Option<(u64, u64)>,
) -> Option<u64> {
    response_len.or_else(|| match range {
        None => listed_size,
        Some((start, end)) => end.checked_sub(start).and_then(|len| len.checked_add(1)),
    })
}

/// 闭区间转换为 HTTP Range 头的取值。
fn range_header_value(start: u64, end: u64) -> Result<HeaderValue, ClientError> {
    let value = format!("bytes={start}-{end}");
    HeaderValue::from_str(&value)
        .map_err(|_| ClientError::InvalidHeader(format!("无效的下载区间: bytes={start}-{end}")))
}

pub(crate) struct DownloadContent {
    response: Response,
}

impl DownloadContent {
    pub(crate) fn content_length(&self) -> Option<u64> {
        self.response.content_length()
    }

    pub(crate) async fn next_chunk(
        &mut self,
    ) -> Result<Option<impl AsRef<[u8]> + use<>>, ClientError> {
        Ok(self
            .response
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)?)
    }
}

impl PersonalClient<'_> {
    pub(crate) async fn download_link(
        &self,
        file_id: &str,
    ) -> Result<DownloadLink<'_>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Response {
            #[serde(flatten)]
            base: crate::models::common::BaseResp,
            data: Option<crate::models::download::DownloadUrlData>,
        }

        let response: Response = self
            .request(
                protocol::DOWNLOAD_URL,
                &serde_json::json!({ "fileId": file_id }),
            )
            .await?;
        if !response.base.success {
            return Err(ClientError::Api(format_api_error(
                "获取下载链接失败",
                response.base.message.as_deref().unwrap_or("未知错误"),
                None,
            )));
        }
        let data = response
            .data
            .ok_or_else(|| ClientError::Api("获取下载链接失败: 无数据".into()))?;
        let url = data
            .cdn_url
            .filter(|url| !url.is_empty())
            .or_else(|| data.url.filter(|url| !url.is_empty()))
            .ok_or_else(|| ClientError::Api("获取下载链接失败: URL为空".into()))?;
        Ok(DownloadLink {
            client: self.http_client,
            url,
            name: data.file_name,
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
        .map_err(reqwest::Error::without_url)?;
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
        return Err(ClientError::Api(format!(
            "分片 {part_number} 上传失败: HTTP {}",
            status.as_u16()
        )));
    }
    trace.finish(status, &response);
    response.map_err(reqwest::Error::without_url)?;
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
            assert!(matches!(error, ClientError::TransferStalled(_)));
            let message = error.to_string();
            assert!(message.contains("分片 2 上传超时"));
            assert!(message.contains(&format!(
                "phase={phase} idle_seconds=90 body_bytes={bytes} part_bytes=10"
            )));
        }
    }
}
