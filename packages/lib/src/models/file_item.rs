//! 路径列表返回的文件与目录类型。

use super::list::PersonalThumbnail;
use chrono::{DateTime, Utc};
use std::fmt;

/// 列表条目的类型。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EntryKind {
    /// 普通文件。
    File,
    /// 目录。
    Folder,
}

/// 从个人云文件条目获得的标识。只应在同一账号下复用，文件删除后可能失效。
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct FileId(pub(crate) String);

impl fmt::Debug for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileId").finish_non_exhaustive()
    }
}

/// 列表中单个云端文件或目录的元数据。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct FileItem {
    /// 可传给 [`crate::PersonalDrive::open_file_by_id`] 的标识。目录或未提供有效标识时为 None。
    pub id: Option<FileId>,
    /// 条目名称，不含父路径。
    pub name: String,
    /// 文件或目录。
    pub kind: EntryKind,
    /// 文件大小（字节），缺失或无效时为 None。
    pub size: Option<u64>,
    /// 修改时间，未提供时区的时间按 UTC 解析。
    pub modified: Option<DateTime<Utc>>,
    /// 仅在列表请求启用缩略图时填充。目录始终为空。
    pub thumbnails: Thumbnails,
    /// 服务端提供的内容摘要。
    pub content_hash: Option<String>,
    /// 内容摘要使用的算法。
    pub content_hash_algorithm: Option<String>,
}

/// 临时签名地址。请勿记录到日志，失效后重新列目录获取。
#[derive(Clone, Default)]
pub struct Thumbnails {
    small: Option<String>,
    large: Option<String>,
    original: Option<String>,
}

impl Thumbnails {
    pub(crate) fn from_urls(urls: Vec<PersonalThumbnail>, include_original: bool) -> Self {
        let mut result = Self::default();
        for entry in urls {
            let Some(url) = entry.url.filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            let Some(style) = entry.style else { continue };
            let slot = if style.eq_ignore_ascii_case("small") {
                &mut result.small
            } else if style.eq_ignore_ascii_case("large") {
                &mut result.large
            } else if include_original && style.eq_ignore_ascii_case("original") {
                &mut result.original
            } else {
                continue;
            };
            slot.get_or_insert(url);
        }
        result
    }

    /// 小缩略图地址。
    pub fn small(&self) -> Option<&str> {
        self.small.as_deref()
    }
    /// 大缩略图地址。
    pub fn large(&self) -> Option<&str> {
        self.large.as_deref()
    }
    /// 原图规格地址，需显式请求。
    pub fn original(&self) -> Option<&str> {
        self.original.as_deref()
    }
    /// 优先使用大缩略图，其次使用小缩略图，避免意外加载原图。
    pub fn preferred(&self) -> Option<&str> {
        self.large().or_else(|| self.small())
    }
    /// 所有规格都没有可用地址。
    pub fn is_empty(&self) -> bool {
        self.preferred().is_none() && self.original.is_none()
    }
}

impl fmt::Debug for Thumbnails {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Thumbnails")
            .field("has_small", &self.small.is_some())
            .field("has_large", &self.large.is_some())
            .field("has_original", &self.original.is_some())
            .finish()
    }
}

/// 构造测试条目（vendored 补丁）。
///
/// `FileItem` 是 `#[non_exhaustive]`，宿主 crate 无法用字面量构造；脱网单测
/// 需要假条目时调用这里。仅测试用途，不出现在文档里。
#[doc(hidden)]
impl FileItem {
    pub fn for_test(
        name: &str,
        kind: EntryKind,
        size: Option<u64>,
        modified: Option<DateTime<Utc>>,
        content_hash: Option<&str>,
    ) -> Self {
        Self {
            id: None,
            name: name.to_owned(),
            kind,
            size,
            modified,
            thumbnails: Thumbnails::default(),
            content_hash: content_hash.map(str::to_owned),
            content_hash_algorithm: None,
        }
    }
}
