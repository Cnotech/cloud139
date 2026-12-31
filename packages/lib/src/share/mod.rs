//! 个人云分享。链接和提取信息只在主动查看时交付。
use crate::{ClientError, ClientErrorDetail};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::fmt;
mod input;
pub use input::{
    ShareId, ShareLink, SharePage, validate_code, validate_directory, validate_sources,
};

/// 分享业务错误，独立于登录及网络错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ShareError {
    /// 需要提取码。
    #[error("需要提取码")]
    CodeRequired,
    /// 提取码错误。
    #[error("提取码错误")]
    CodeInvalid,
    /// 分享已过期。
    #[error("分享已过期")]
    Expired,
    /// 分享已取消。
    #[error("分享已取消")]
    Cancelled,
    /// 无权访问分享。
    #[error("无权访问分享")]
    AccessDenied,
    /// 需要额外安全验证。
    #[error("需要额外安全验证")]
    VerificationRequired,
    /// 未找到本人发出的分享。
    #[error("未找到本人发出的分享")]
    NotFound,
    /// 分享内路径不存在。
    #[error("分享内路径不存在")]
    PathNotFound,
    /// 目标不是目录。
    #[error("目标不是目录")]
    NotDirectory,
    /// 分享内路径重名。
    #[error("分享内路径重名")]
    PathAmbiguous,
    /// 请选择同一目录下可分享且不重复的条目。
    #[error("请选择同一目录下可分享且不重复的条目")]
    SelectionInvalid,
    /// 结果未确认，分享可能已生效，请用 share ls 和 share show 核对，必要时取消分享。
    #[error("结果未确认，分享可能已生效，请用 share ls 和 share show 核对，必要时取消分享")]
    Unconfirmed,
    /// 分享响应不完整或分页发生变化。
    #[error("分享响应不完整或分页发生变化")]
    ProtocolError,
    /// 云端拒绝分享操作。
    #[error("云端拒绝分享操作")]
    RemoteError,
}
impl ShareError {
    /// 可用于脚本判断的稳定错误码。
    pub fn code(self) -> &'static str {
        match self {
            Self::CodeRequired => "share_code_required",
            Self::CodeInvalid => "share_code_invalid",
            Self::Expired => "share_expired",
            Self::Cancelled => "share_cancelled",
            Self::AccessDenied => "share_access_denied",
            Self::VerificationRequired => "share_verification_required",
            Self::NotFound => "share_not_found",
            Self::PathNotFound => "share_path_not_found",
            Self::NotDirectory => "share_not_directory",
            Self::PathAmbiguous => "share_path_ambiguous",
            Self::SelectionInvalid => "share_selection_invalid",
            Self::Unconfirmed => "share_unconfirmed",
            Self::ProtocolError => "share_protocol_error",
            Self::RemoteError => "share_remote_error",
        }
    }
    pub(crate) fn error(self) -> ClientError {
        self.wrap(None)
    }
    pub(crate) fn wrap(self, cause: Option<ClientError>) -> ClientError {
        let e = ClientError::new(ClientErrorDetail::Share {
            reason: self,
            source: cause.map(Box::new),
        });
        if self == Self::Unconfirmed {
            e.uncertain()
        } else {
            e
        }
    }
    /// 从库错误中读取分享分类。
    pub fn from_error(e: &ClientError) -> Option<Self> {
        match e.detail() {
            ClientErrorDetail::Share { reason, .. } => Some(*reason),
            _ => None,
        }
    }
}
/// 新建分享的有效期限。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum Expiry {
    /// 长期。
    #[default]
    #[serde(rename = "forever")]
    Forever,
    /// 七天。
    #[serde(rename = "7d")]
    Week,
    /// 一天。
    #[serde(rename = "1d")]
    Day,
}
// 云端可能为无需提取码的分享返回内部用码，仅用于创建后核对。
pub(crate) fn recipient_code(code: Option<String>, no_code: Option<bool>) -> Option<String> {
    code.filter(|_| no_code != Some(true))
}

/// 分享设置。默认长期有效、需要提取码。
#[derive(Debug, Clone, Copy, Default)]
pub struct ShareOptions {
    /// 有效期限。
    pub expires: Expiry,
    /// 设为 true 时，接收者无需提取码。
    pub no_code: bool,
}
/// 发出记录的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// 当前有效。
    Active,
    /// 已到期。
    Expired,
    /// 已失效。
    Invalid,
    /// 无法判断。
    Unknown,
}
/// 创建并复核范围后的结果。
#[non_exhaustive]
pub struct CreatedShare {
    /// 分享标识。
    pub id: ShareId,
    /// 云端返回的原始链接。
    pub url: String,
    /// 可提供给接收者的提取码。无需提取码时为 None。
    pub code: Option<String>,
    /// 接收者是否无需提取码。云端未明确返回时采用创建设置。
    pub no_code: bool,
    /// 已核实的直属项数。
    pub item_count: usize,
    /// 创建所选的期限。
    pub expires: Expiry,
    /// 云端返回的到期时间。
    pub expires_at: Option<DateTime<Utc>>,
}
/// 不含复制文案的发出记录。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Summary {
    /// 分享标识。
    pub id: ShareId,
    /// 显示名。
    pub name: String,
    /// 当前状态。
    pub status: Status,
    /// 创建时间。
    pub created_at: Option<DateTime<Utc>>,
    /// 是否长期有效。
    pub permanent: Option<bool>,
    /// 到期时间。
    pub expires_at: Option<DateTime<Utc>>,
    /// 下载次数。
    pub downloads: Option<u64>,
    /// 转存次数。
    pub saves: Option<u64>,
    /// 浏览次数。
    pub views: Option<u64>,
}
/// 本人发出的分享详情。
#[non_exhaustive]
pub struct ShareDetail {
    /// 分享摘要。
    pub summary: Summary,
    /// 可供复制的链接。
    pub url: Option<String>,
    /// 可供复制的提取码。无需提取码时为 None。
    pub code: Option<String>,
    /// true 表示无需提取码，false 表示需要提取码，None 表示提取方式未知。
    pub no_code: Option<bool>,
}
/// 发出记录页。
#[derive(Debug)]
#[non_exhaustive]
pub struct ShareList {
    /// 记录总数。
    pub total: usize,
    /// 当前页。
    pub items: Vec<Summary>,
}
/// 分享内的只读条目。
#[derive(Debug)]
#[non_exhaustive]
pub struct SharedEntry {
    pub(crate) link: ShareId,
    pub(crate) resource: Option<ShareId>,
    /// 由分享端提供的 SHA-256，缺失或其他算法时为空。
    pub sha256: Option<String>,
    pub(crate) id: ShareId,
    /// 原始名称。
    pub name: String,
    /// 相对于分享根的绝对路径。
    pub path: String,
    /// 文件夹或文件。
    pub kind: crate::EntryKind,
    /// 文件字节数。
    pub size: Option<u64>,
    /// 最后修改时间。
    pub modified_at: Option<DateTime<Utc>>,
}
/// 一层分享目录，未读到末尾时总数可能未知。
#[derive(Debug)]
#[non_exhaustive]
pub struct SharedDirectory {
    /// 分享标题。
    pub name: String,
    /// 是否长期。
    pub permanent: Option<bool>,
    /// 到期时间。
    pub expires_at: Option<DateTime<Utc>>,
    /// 当前目录。
    pub path: String,
    /// 直属条目总数。
    pub total: Option<usize>,
    /// 当前页条目。
    pub items: Vec<SharedEntry>,
}
/// 单条取消结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CancelStatus {
    /// 已确认撤销。
    Cancelled,
    /// 明确失败。
    Failed,
    /// 未能确认。
    Unconfirmed,
}
/// 撤销回执。
#[derive(Debug)]
#[non_exhaustive]
pub struct CancelItem {
    /// 分享标识。
    pub id: ShareId,
    /// 操作状态。
    pub status: CancelStatus,
    /// 失败分类。
    pub error_code: Option<&'static str>,
}
/// 保留输入顺序的撤销结果。
#[derive(Debug)]
#[non_exhaustive]
pub struct CancelReport {
    /// 每条记录的处理结果。
    pub items: Vec<CancelItem>,
}
macro_rules! redacted {
 ($($t:ty),+) => {$(impl fmt::Debug for $t {fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(concat!(stringify!($t),"(..)"))}})+}
}
redacted!(ShareId, ShareLink, CreatedShare, ShareDetail);

impl SharedEntry {
    /// 同一分享内的条目指纹，供复核浏览选择使用，不提供访问权限。
    pub fn fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        for part in [self.link.as_str(), self.id.as_str()] {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part);
        }
        hex::encode(hash.finalize())
    }
}

/// 单个分享条目的云端转存进度。
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveStatus {
    /// 尚未完成。
    Pending,
    /// 云端已返回新对象的个人云标识。
    Saved(String),
    /// 云端明确返回失败。
    Failed,
}
