//! 处理 CDN 返回的单段下载响应。所有错误都应排除签名地址。

use crate::error::ClientError;
use crate::models::stream::{ByteRange, ContentRange, OpenedFile};
use futures_util::StreamExt;
use reqwest::{
    Response, StatusCode,
    header::{CONTENT_ENCODING, CONTENT_RANGE, CONTENT_TYPE},
};

pub(super) fn range_header(range: ByteRange) -> String {
    match range {
        ByteRange::Inclusive { start, end } => format!("bytes={start}-{end}"),
        ByteRange::From(start) => format!("bytes={start}-"),
        ByteRange::Suffix(length) => format!("bytes=-{length}"),
    }
}

fn decimal(value: &str) -> Option<u64> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn content_range(response: &Response) -> Option<(&str, &str)> {
    let mut values = response.headers().get_all(CONTENT_RANGE).iter();
    let value = values.next()?.to_str().ok()?;
    let (unit, rest) = value.split_once(' ')?;
    if values.next().is_some() || !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    rest.split_once('/')
}

fn parse_range(response: &Response, request: ByteRange) -> Option<(ContentRange, u64)> {
    let (span, size) = content_range(response)?;
    let total_size = if size == "*" {
        None
    } else {
        Some(decimal(size)?)
    };
    let (first, last) = span.split_once('-')?;
    let start = decimal(first)?;
    let end = decimal(last)?;
    let length = end.checked_sub(start)?.checked_add(1)?;
    if total_size.is_some_and(|n| end >= n)
        || response.content_length().is_some_and(|n| n != length)
    {
        return None;
    }
    let matches = match request {
        ByteRange::Inclusive {
            start: first,
            end: last,
        } => start == first && end <= last,
        ByteRange::From(first) => start == first,
        ByteRange::Suffix(n) => {
            length <= n
                && total_size.is_none_or(|size| end == size - 1 && start == size.saturating_sub(n))
        }
    };
    matches.then_some((
        ContentRange {
            start,
            end,
            total_size,
        },
        length,
    ))
}

pub(super) fn open_response(
    response: Response,
    request: Option<ByteRange>,
    listed_size: Option<u64>,
) -> Result<OpenedFile, ClientError> {
    if response.status() == StatusCode::RANGE_NOT_SATISFIABLE && request.is_some() {
        let total_size = content_range(&response)
            .and_then(|(span, size)| if span == "*" { decimal(size) } else { None });
        return Err(ClientError::new(
            crate::ClientErrorDetail::RangeNotSatisfiable { total_size },
        ));
    }
    let response = response.error_for_status().map_err(ClientError::http)?;
    let (range, length) = match response.status() {
        StatusCode::OK => (None, response.content_length().or(listed_size)),
        StatusCode::PARTIAL_CONTENT => {
            let headers = response.headers();
            let multipart = headers
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.split(';').next())
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("multipart/byteranges"));
            if multipart
                || headers
                    .get(CONTENT_ENCODING)
                    .is_some_and(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
            {
                return Err(ClientError::new(crate::ClientErrorDetail::Api(
                    "不支持多段或编码后的分段响应".into(),
                )));
            }
            let (range, length) =
                request
                    .and_then(|r| parse_range(&response, r))
                    .ok_or_else(|| {
                        ClientError::new(crate::ClientErrorDetail::Api(
                            "下载响应的 Content-Range 缺失、无效或与请求不符".into(),
                        ))
                    })?;
            (Some(range), Some(length))
        }
        status => {
            return Err(ClientError::new(crate::ClientErrorDetail::Api(
                crate::error::ApiError::status(
                    format!("下载内容响应状态异常: HTTP {}", status.as_u16()),
                    status.as_u16(),
                ),
            )));
        }
    };
    let body = response
        .bytes_stream()
        .map(|chunk| chunk.map_err(ClientError::http));
    Ok(OpenedFile::new(length, range, body))
}
