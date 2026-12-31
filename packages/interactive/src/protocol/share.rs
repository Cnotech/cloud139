//! 仅随原会话传递，不得写入任务、诊断或共享快照。
use super::Item;
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize, Deserialize)]
pub enum Action {
    Check(Vec<Item>),
    Create {
        items: Vec<Item>,
        days: Option<u8>,
        no_code: bool,
    },
    List(usize),
    Detail(String),
    Open {
        input: String,
        code: Option<String>,
        path: String,
        page: usize,
    },
    Cancel(Vec<String>),
}
impl Action {
    pub fn writes(&self) -> bool {
        matches!(self, Self::Create { .. } | Self::Cancel(_))
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub name: String,
    pub status: cloud139::share::Status,
    pub created_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub permanent: Option<bool>,
}
#[derive(Clone, Serialize, Deserialize)]
pub enum Source {
    Created {
        id: String,
        count: usize,
        days: Option<u8>,
        expires_at: Option<i64>,
    },
    Sent {
        record: Record,
        views: Option<u64>,
        downloads: Option<u64>,
        saves: Option<u64>,
    },
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Detail {
    pub source: Source,
    pub url: Option<String>,
    pub code: Option<String>,
    pub no_code: Option<bool>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Access {
    pub input: String,
    pub code: Option<String>,
}
impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShareAccess(..)")
    }
}
pub(crate) fn item(entry: &cloud139::share::SharedEntry) -> Item {
    Item {
        id: format!("share:{}", entry.fingerprint()),
        path: entry.path.clone(),
        name: entry.name.clone(),
        dir: entry.kind == cloud139::EntryKind::Folder,
        size: entry.size,
        modified: entry.modified_at.map(|t| t.timestamp()),
        remaining_days: None,
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub enum Reply {
    Checked(Vec<Item>),
    List {
        records: Vec<Record>,
        total: usize,
    },
    Detail(Detail),
    Folder {
        items: Vec<Item>,
        permanent: Option<bool>,
        expires_at: Option<i64>,
        title: String,
        total: Option<usize>,
    },
    Cancelled(Vec<(String, cloud139::share::CancelStatus)>),
    Error {
        code: String,
        message: String,
    },
}
impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShareAction(..)")
    }
}
impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShareReply(..)")
    }
}
