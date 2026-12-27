//! 远端文件的单个字节区间和流式读取接口。

use crate::error::ClientError;
use bytes::Bytes;
use futures_util::Stream;
use std::{
    fmt,
    ops::RangeInclusive,
    pin::Pin,
    task::{Context, Poll},
};

/// 从零开始的字节范围。一次只能请求一个区间。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ByteRange {
    /// 包含起止位置。
    Inclusive {
        /// 首字节的偏移量。
        start: u64,
        /// 最后一个字节的偏移量。
        end: u64,
    },
    /// 从指定偏移量读到末尾。
    From(u64),
    /// 文件末尾的非零字节数。
    Suffix(u64),
}

/// 打开下载流的选项。默认请求整个文件。
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct OpenFileOptions {
    /// 不指定时读取整个文件。
    pub range: Option<ByteRange>,
}

impl OpenFileOptions {
    /// 请求闭区间，例如 2..=5 表示从偏移量 2 开始取 4 字节。
    pub fn range(range: RangeInclusive<u64>) -> Self {
        let (start, end) = range.into_inner();
        Self {
            range: Some(ByteRange::Inclusive { start, end }),
        }
    }

    /// 读取指定偏移量起的剩余内容。
    pub fn from_offset(start: u64) -> Self {
        Self {
            range: Some(ByteRange::From(start)),
        }
    }

    /// 读取最后若干字节。
    pub fn suffix(length: u64) -> Self {
        Self {
            range: Some(ByteRange::Suffix(length)),
        }
    }

    pub(crate) fn validate(&self) -> Result<(), ClientError> {
        match self.range {
            Some(ByteRange::Inclusive { start, end }) if start > end => {
                Err(ClientError::new(crate::ClientErrorDetail::InvalidRange))
            }
            Some(ByteRange::Suffix(0)) => {
                Err(ClientError::new(crate::ClientErrorDetail::InvalidRange))
            }
            _ => Ok(()),
        }
    }
}

/// 服务端实际返回的闭区间，包含起止位置。完整大小未知时为 None。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContentRange {
    /// 响应首字节的偏移量。
    pub start: u64,
    /// 响应末字节的偏移量。
    pub end: u64,
    /// 文件总字节数，未知时为 None。
    pub total_size: Option<u64>,
}

/// 按需读取的文件流。读取失败时返回一次错误并结束，丢弃流可停止读取。
/// 流独立持有响应，不借用客户端。
pub struct OpenedFile {
    length: Option<u64>,
    range: Option<ContentRange>,
    remaining: Option<u64>,
    body: Option<futures_util::stream::BoxStream<'static, Result<Bytes, ClientError>>>,
}

impl OpenedFile {
    pub(crate) fn new(
        length: Option<u64>,
        range: Option<ContentRange>,
        body: impl Stream<Item = Result<Bytes, ClientError>> + Send + 'static,
    ) -> Self {
        Self {
            length,
            range,
            remaining: length,
            body: Some(Box::pin(body)),
        }
    }

    /// 本次响应的预期字节数。整文件没有长度头时使用列表大小，仍未知则返回 None。
    pub fn content_length(&self) -> Option<u64> {
        self.length
    }
    /// 远端完整文件大小，可能未知。
    pub fn total_size(&self) -> Option<u64> {
        match self.range {
            Some(range) => range.total_size,
            None => self.length,
        }
    }
    /// 实际分段范围。整文件响应（包括服务端忽略区间）返回 None。
    pub fn content_range(&self) -> Option<ContentRange> {
        self.range
    }
    /// 服务端是否返回了有效的分段响应。
    pub fn is_partial(&self) -> bool {
        self.range.is_some()
    }
}

impl fmt::Debug for OpenedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenedFile")
            .field("length", &self.length)
            .field("range", &self.range)
            .finish_non_exhaustive()
    }
}

impl Stream for OpenedFile {
    type Item = Result<Bytes, ClientError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(body) = self.body.as_mut() else {
            return Poll::Ready(None);
        };
        let error = match std::task::ready!(body.as_mut().poll_next(cx)) {
            Some(Ok(chunk)) => {
                if let Some(remaining) = &mut self.remaining {
                    if let Some(left) = remaining.checked_sub(chunk.len() as u64) {
                        *remaining = left;
                    } else {
                        self.body = None;
                        return Poll::Ready(Some(Err(ClientError::new(
                            crate::ClientErrorDetail::Api("下载内容超过预期长度".into()),
                        ))));
                    }
                }
                return Poll::Ready(Some(Ok(chunk)));
            }
            Some(Err(error)) => Some(error),
            None if self.remaining.is_some_and(|n| n > 0) => Some(ClientError::new(
                crate::ClientErrorDetail::Api("下载内容短于预期长度".into()),
            )),
            None => None,
        };
        self.body = None;
        Poll::Ready(error.map(Err))
    }
}
