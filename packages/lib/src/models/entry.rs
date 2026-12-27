//! 路径列表返回的文件与目录类型。

use super::list::{PersonalEntry, PersonalThumbnail, parse_personal_time};
use crate::error::ClientError;
use crate::protocol;
use crate::utils::remote_path;
use chrono::{DateTime, Utc};
use std::fmt;

/// 云端目录的排序方式，同一分页游标始终使用相同排序。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum ListOrder {
    /// 名称升序。
    NameAsc,
    /// 名称降序。
    NameDesc,
    /// 最早修改的条目在前。
    ModifiedAsc,
    /// 最近修改的条目在前。
    #[default]
    ModifiedDesc,
}

/// 仅对本次读取的直属条目请求指定规格。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThumbnailMode {
    /// 不请求缩略图。
    #[default]
    None,
    /// 请求 Small 和 Large。
    Standard,
    /// 额外请求 Original。
    WithOriginal,
}

/// 列表条目的类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EntryKind {
    /// 普通文件。
    File,
    /// 目录。
    Folder,
}

/// 云端条目引用。普通字符串始终表示路径，原始 ID 需显式使用 [`Self::Id`]。
/// 单个条目可传 `&str`、`&String`、`EntryRef` 或 `&Entry`。批量源用切片，
/// 可混用路径、ID 和 `(&entry).into()`。同一账号内建议保存路径和 ID。
/// [Entry::path] 缺失时，借用条目相当于只传 ID。根 ID `/` 等同根路径。
///
/// | 操作（含选项版本） | 推荐输入 | 只给非根 ID | 同时给路径和 ID |
/// |---|---|---|---|
/// | `resolve_id` | ID | 本地格式校验 | 取 ID，不查询路径 |
/// | `open_file`、`download_url`、单文件下载 | ID 或条目 | 直接取链接，名称可能依赖响应 | 直接用 ID |
/// | `list`、`list_pages` | 浏览用 ID，需路径时保留路径 | 跳过祖先，路径可能缺失 | 复核目录身份 |
/// | `metadata`、`search` 范围、`list_recursive`、递归下载 | 路径或带路径条目 | 需反查 | 复核身份 |
/// | `prepare_remove`、`remove`、`rename` 源 | 路径和 ID | 需反查 | 复核身份 |
/// | `cp`、`mv` 源和目标 | 路径和 ID | 合并反查 | 复核身份、冲突及子树 |
///
/// 需要反查时默认在请求前返回 [crate::ClientErrorKind::PathRequired]。
/// 可显式调用 [crate::PersonalDrive::locate_entry] 或使用
/// [crate::Cloud139Builder::id_lookup_policy] 启用 [crate::IdLookupPolicy::Allow]。
/// 沿父目录 ID 逐层查询，复用同批祖先。路径超过 256 层、单次超过 100000 个唯一条目或发现循环时停止。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryRef<'a> {
    /// 云端路径，根目录为 `/`。
    Path(&'a str),
    /// 云端条目标识，根目录为 `/`。
    Id(&'a str),
    /// 同时保存云端路径和预期标识。
    Located {
        /// 云端路径。
        path: &'a str,
        /// 同一账号下的预期标识。
        id: &'a str,
    },
}

impl fmt::Debug for EntryRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(path) => f.debug_tuple("Path").field(path).finish(),
            Self::Located { path, .. } => f.debug_tuple("Located").field(path).finish(),
            Self::Id(_) => f.write_str("Id(..)"),
        }
    }
}

impl<'a> From<&'a str> for EntryRef<'a> {
    fn from(path: &'a str) -> Self {
        Self::Path(path)
    }
}

impl<'a> From<&'a String> for EntryRef<'a> {
    fn from(path: &'a String) -> Self {
        Self::Path(path)
    }
}

impl<'a> From<&'a Entry> for EntryRef<'a> {
    fn from(entry: &'a Entry) -> Self {
        match &entry.path {
            Some(path) => Self::Located {
                path,
                id: &entry.id,
            },
            None => Self::Id(&entry.id),
        }
    }
}

/// 列表中单个云端文件或目录的元数据。
#[derive(Clone)]
#[non_exhaustive]
pub struct Entry {
    /// 已知的云端绝对路径。仅按父目录 ID 列表或离线构造时可能缺失。
    pub path: Option<String>,
    /// 同一账号下可以复用的文件或目录标识。根目录为 `/`。
    pub id: String,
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

impl Entry {
    /// 在本地构造文件或目录条目，缩略图为空，其余可选元数据均为 `None`。
    ///
    /// 此方法不校验 ID 或访问云端。将条目传给云端操作时，请使用同一账号下的真实 ID。
    pub fn new(id: impl Into<String>, name: impl Into<String>, kind: EntryKind) -> Self {
        Self {
            path: None,
            id: id.into(),
            name: name.into(),
            kind,
            size: None,
            modified: None,
            thumbnails: Thumbnails::default(),
            content_hash: None,
            content_hash_algorithm: None,
        }
    }

    /// 从列表响应构造条目。已知父路径时校验名称并补全云端路径。
    pub(crate) fn from_personal(
        item: PersonalEntry,
        mode: ThumbnailMode,
        parent: Option<&str>,
    ) -> Result<Self, ClientError> {
        let kind = item
            .file_type
            .map(EntryKind::from)
            .ok_or_else(|| ClientError::api("云端条目缺少类型".into()))?;
        let id = item
            .file_id
            .filter(|id| protocol::is_non_root_file_id(id))
            .ok_or_else(|| ClientError::api("云端条目标识缺失或无效".into()))?;
        let name = item
            .name
            .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
        let path = if let Some(parent) = parent {
            remote_path::validate_name(&name)?;
            Some(remote_path::cloud_child_path(parent, &name))
        } else {
            None
        };
        let thumbnails = if kind == EntryKind::File && mode != ThumbnailMode::None {
            Thumbnails::from_urls(
                item.thumbnail_urls.unwrap_or_default(),
                mode == ThumbnailMode::WithOriginal,
            )
        } else {
            Thumbnails::default()
        };
        Ok(Self {
            path,
            id,
            kind,
            thumbnails,
            name,
            size: item.size.and_then(|n| n.try_into().ok()),
            modified: item.updated_at.as_deref().and_then(parse_personal_time),
            content_hash: item.content_hash,
            content_hash_algorithm: item.content_hash_algorithm,
        })
    }

    /// 是否为普通文件。
    pub fn is_file(&self) -> bool {
        self.kind == EntryKind::File
    }
    /// 是否为目录。
    pub fn is_folder(&self) -> bool {
        self.kind == EntryKind::Folder
    }
    /// 是否为个人云根目录。
    pub fn is_root(&self) -> bool {
        self.id == protocol::ROOT_FILE_ID
    }
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("size", &self.size)
            .field("modified", &self.modified)
            .field("thumbnails", &self.thumbnails)
            .finish_non_exhaustive()
    }
}

/// 临时签名地址。请勿记录到日志，失效后重新列目录获取。
#[derive(Clone, Default)]
pub struct Thumbnails {
    small: Option<String>,
    large: Option<String>,
    original: Option<String>,
}

impl Thumbnails {
    fn from_urls(urls: Vec<PersonalThumbnail>, include_original: bool) -> Self {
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

/// 解析路径后复核调用方提供的条目标识，避免误操作同名替代项。
pub(crate) fn check_id(expected: Option<&str>, actual: &str) -> Result<(), ClientError> {
    if expected.is_some_and(|id| id != actual) {
        return Err(crate::ClientError::new(
            crate::ClientErrorDetail::EntryChanged("云端条目标识已变更".into()),
        ));
    }
    Ok(())
}

/// 已完成本地校验的定位参数。根目录的两种写法都规范为根路径。
pub(crate) enum Target {
    Path(String),
    Id(String),
    Located { path: String, id: String },
}

impl Target {
    pub(crate) fn new(entry: EntryRef<'_>) -> Result<Self, ClientError> {
        match entry {
            EntryRef::Located { path, id } => {
                let path = remote_path::normalize(path)?;
                if path == "/" && id == "/" {
                    return Ok(Self::Path(path));
                }
                if path == "/" || !protocol::is_non_root_file_id(id) {
                    return Err(ClientError::new(crate::ClientErrorDetail::InvalidEntryId));
                }
                Ok(Self::Located {
                    path,
                    id: id.to_owned(),
                })
            }
            EntryRef::Path(path) => remote_path::normalize(path).map(Self::Path),
            EntryRef::Id(protocol::ROOT_FILE_ID) => Ok(Self::Path("/".into())),
            EntryRef::Id(id) if protocol::is_non_root_file_id(id) => Ok(Self::Id(id.into())),
            EntryRef::Id(_) => Err(crate::ClientError::new(
                crate::ClientErrorDetail::InvalidEntryId,
            )),
        }
    }

    pub(crate) fn check_lookup(&self, policy: crate::IdLookupPolicy) -> Result<(), ClientError> {
        if matches!(self, Self::Id(_)) && policy == crate::IdLookupPolicy::Deny {
            return Err(ClientError::new(crate::ClientErrorDetail::PathRequired));
        }
        Ok(())
    }

    pub(crate) fn with_policy(self, policy: crate::IdLookupPolicy) -> Result<Self, ClientError> {
        self.check_lookup(policy)?;
        Ok(self)
    }

    pub(crate) fn into_path(self) -> Result<(String, Option<String>), ClientError> {
        match self {
            Self::Path(path) => Ok((path, None)),
            Self::Located { path, id } => Ok((path, Some(id))),
            Self::Id(_) => Err(ClientError::new(crate::ClientErrorDetail::PathRequired)),
        }
    }

    pub(crate) fn non_root(entry: EntryRef<'_>) -> Result<Self, ClientError> {
        match Self::new(entry)? {
            Self::Path(path) if path == "/" => Err(ClientError::new(
                crate::ClientErrorDetail::CannotOperateOnRoot,
            )),
            target => Ok(target),
        }
    }
}
