//! 队列独立管理写入证据的存储格式。旧版记录未使用版本封装。
use cloud139::{ClientError, execution as sdk};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Serialize, Deserialize)]
struct Record<T> {
    version: u32,
    data: T,
}

pub(super) fn encode<T: Serialize>(data: &T) -> anyhow::Result<String> {
    Ok(serde_json::to_string(&Record { version: 1, data })?)
}

pub(super) fn decode<T: DeserializeOwned>(raw: &str) -> anyhow::Result<T> {
    let value: serde_json::Value = serde_json::from_str(raw)?;
    if value.get("version").is_none() {
        return Ok(serde_json::from_value(value)?);
    }
    let record: Record<T> = serde_json::from_value(value)?;
    anyhow::ensure!(record.version == 1, "不支持的任务证据版本");
    Ok(record.data)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub(super) enum BatchKind {
    #[serde(alias = "复制")]
    Copy,
    #[serde(alias = "移动")]
    Move,
    #[serde(alias = "移入回收站")]
    Remove,
    #[serde(alias = "还原回收站条目")]
    Restore,
    #[serde(alias = "永久删除回收站条目", alias = "永久删除")]
    Purge,
}
impl BatchKind {
    pub(super) fn matches(self, step: &super::Step) -> bool {
        use crate::protocol::{Decision, Operation};
        matches!(
            (&step.op, self),
            (Operation::Copy, Self::Copy)
                | (Operation::Move, Self::Move)
                | (Operation::Restore, Self::Restore)
                | (Operation::Purge, Self::Purge)
                | (Operation::Remove, Self::Remove)
        ) || (step.op == Operation::Upload
            && step.decision == Decision::Overwrite
            && self == Self::Remove)
    }
}
impl From<BatchKind> for sdk::BatchOperation {
    fn from(kind: BatchKind) -> Self {
        match kind {
            BatchKind::Copy => Self::Copy,
            BatchKind::Move => Self::Move,
            BatchKind::Remove => Self::Remove,
            BatchKind::Restore => Self::Restore,
            BatchKind::Purge => Self::Purge,
        }
    }
}

/// 不包含凭据或签名地址的逐步执行记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) enum Step {
    /// 创建目录。
    Mkdir { parent: String, name: String },
    /// 改名。
    Rename { id: String, name: String },
    /// 批量操作。
    Batch {
        operation: BatchKind,
        sources: Vec<String>,
        target: Option<String>,
    },
    /// 创建上传。
    Upload {
        parent: String,
        name: String,
        size: u64,
        sha256: String,
    },
    /// 完成上传。
    CompleteUpload {
        parent: String,
        id: String,
        size: u64,
        sha256: String,
    },
    /// 发布已完成的下载临时文件。
    Publish {
        path: std::path::PathBuf,
        temporary: std::path::PathBuf,
        sha256: String,
    },
}

/// 已返回的写入凭据。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) enum Receipt {
    /// 写入明确完成。
    Done,
    /// 返回新建对象 ID。
    Object(String),
    /// 创建上传返回的对象 ID，以及是否已经完成。
    Upload { id: String, completed: bool },
    /// 批量任务标识，必须先保存才能轮询。
    Batch(String),
    /// 按请求顺序列出的逐项结果。
    BatchResults(Vec<BatchItem>),
}

/// 单个批量源条目的结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) enum BatchItem {
    /// 明确完成。
    Done,
    /// 明确失败。
    Failed,
    /// 返回证据不足或相互矛盾。
    Unknown,
}

/// 服务执行边界。回调返回错误时立即停止向后执行。
#[derive(Debug, Clone)]
pub(super) enum Event {
    /// 读取或分片之间的控制检查。
    Check,
    /// 此事件成功返回后，才允许尝试可见写入。
    Intent(Step),
    /// 立即保存服务端结果。
    Receipt(Receipt),
}

impl From<sdk::BatchItem> for BatchItem {
    fn from(value: sdk::BatchItem) -> Self {
        match value {
            sdk::BatchItem::Done => Self::Done,
            sdk::BatchItem::Failed => Self::Failed,
            _ => Self::Unknown,
        }
    }
}

impl TryFrom<sdk::Event> for Event {
    type Error = ClientError;
    fn try_from(event: sdk::Event) -> Result<Self, Self::Error> {
        let unsupported = || ClientError::Other("无法记录未知执行事件，停止执行".into());
        Ok(match event {
            sdk::Event::Check => Self::Check,
            sdk::Event::Intent(step) => Self::Intent(match step {
                sdk::Step::Batch {
                    operation,
                    sources,
                    target,
                    ..
                } => Step::Batch {
                    operation: match operation {
                        sdk::BatchOperation::Copy => BatchKind::Copy,
                        sdk::BatchOperation::Move => BatchKind::Move,
                        sdk::BatchOperation::Remove => BatchKind::Remove,
                        sdk::BatchOperation::Restore => BatchKind::Restore,
                        sdk::BatchOperation::Purge => BatchKind::Purge,
                        _ => return Err(unsupported()),
                    },
                    sources,
                    target,
                },
                sdk::Step::Mkdir { parent, name, .. } => Step::Mkdir { parent, name },
                sdk::Step::Rename { id, name, .. } => Step::Rename { id, name },
                sdk::Step::Upload {
                    parent,
                    name,
                    size,
                    sha256,
                    ..
                } => Step::Upload {
                    parent,
                    name,
                    size,
                    sha256,
                },
                sdk::Step::CompleteUpload {
                    parent,
                    id,
                    size,
                    sha256,
                    ..
                } => Step::CompleteUpload {
                    parent,
                    id,
                    size,
                    sha256,
                },
                sdk::Step::Publish {
                    path,
                    temporary,
                    sha256,
                    ..
                } => Step::Publish {
                    path,
                    temporary,
                    sha256,
                },

                _ => return Err(unsupported()),
            }),
            sdk::Event::Receipt(receipt) => Self::Receipt(match receipt {
                sdk::Receipt::Done => Receipt::Done,
                sdk::Receipt::Object(id) => Receipt::Object(id),
                sdk::Receipt::Upload { id, completed, .. } => Receipt::Upload { id, completed },
                sdk::Receipt::Batch(task) => Receipt::Batch(task),
                sdk::Receipt::BatchResults(items) => {
                    Receipt::BatchResults(items.into_iter().map(Into::into).collect())
                }
                _ => return Err(unsupported()),
            }),
            _ => return Err(unsupported()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prior_batch_evidence_is_readable_but_unknown_versions_are_rejected() {
        let legacy = r#"{"Batch":{"operation":"移动","sources":["a"],"target":"b"}}"#;
        let step: Step = decode(legacy).unwrap();
        assert!(matches!(
            step,
            Step::Batch {
                operation: BatchKind::Move,
                ..
            }
        ));
        let saved = encode(&step).unwrap();
        assert!(decode::<Step>(&saved).is_ok());
        assert!(decode::<Step>(&saved.replace(r#""version":1"#, r#""version":2"#)).is_err());
        assert!(decode::<Vec<Receipt>>(r#"[{"BatchResults":["Done","Unknown"]}]"#).is_ok());
    }
}
