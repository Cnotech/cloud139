//! 只标记从任务库读出的持久化内容，网络响应和用户输入解析失败不能触发清理提示。
use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InvalidRecord(pub &'static str);

impl InvalidRecord {
    pub const TASK: Self = Self("任务记录损坏或格式不兼容");
    pub const RULE: Self = Self("同步规则损坏或格式不兼容");
    pub const EVIDENCE: Self = Self("任务证据损坏或版本不兼容");

    pub fn decode<T: DeserializeOwned>(self, raw: &str) -> Result<T> {
        serde_json::from_str(raw).context(self)
    }

    pub fn read<T: DeserializeOwned>(self, row: &rusqlite::Row<'_>, index: usize) -> Result<T> {
        self.decode(row.get_ref(index)?.as_str().context(self)?)
    }

    pub fn blocks_view(reason: &str) -> bool {
        reason == Self::TASK.0 || reason == Self::RULE.0
    }
}

impl fmt::Display for InvalidRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for InvalidRecord {}
