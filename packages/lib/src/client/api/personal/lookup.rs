//! 按 ID 逐层向上解析路径。缓存仅在本次调用内共享，避免跨操作复用过期的父目录。
use super::client::PersonalClient;
use crate::client::api::response::{api_error, require_success};
use crate::models::{common::BaseResp, list::PersonalEntry};
use crate::protocol::{self, ROOT_FILE_ID};
use crate::utils::remote_path;
use crate::{ClientError, ClientErrorDetail};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeSet, HashMap, HashSet};

const MAX_DEPTH: usize = 256;
const MAX_ENTRIES: usize = 100_000;
// 客户端限制单个请求的大小，避免把很长的源列表一次提交。
const BATCH_SIZE: usize = 100;

#[derive(Deserialize)]
struct LookupResponse<T> {
    #[serde(flatten)]
    base: BaseResp,
    data: Option<T>,
}

impl<T> LookupResponse<T> {
    fn checked(self) -> Result<T, ClientError> {
        require_success(self.base, "查询云端条目失败")?;
        self.data
            .ok_or_else(|| ClientError::api("云端未返回条目详情".into()))
    }
}

impl PersonalEntry {
    fn parent(&self) -> Result<&str, ClientError> {
        self.parent_id
            .as_deref()
            .filter(|id| *id == ROOT_FILE_ID || protocol::is_non_root_file_id(id))
            .ok_or_else(|| ClientError::api("云端条目缺少有效父目录标识".into()))
    }

    fn name(&self) -> Result<&str, ClientError> {
        self.name
            .as_deref()
            .ok_or_else(|| ClientError::api("云端条目缺少名称".into()))
    }

    fn validate(&self, ancestor: bool) -> Result<&str, ClientError> {
        if self.file_type.is_none() || (ancestor && !self.is_folder()) {
            return Err(ClientError::api("云端条目或父目录类型无效".into()));
        }
        remote_path::validate_name(self.name()?)?;
        self.parent()?;
        self.file_id
            .as_deref()
            .ok_or_else(|| ClientError::api("云端条目缺少标识".into()))
    }
}

#[derive(Deserialize)]
struct Batch {
    #[serde(rename = "batchFileResults", default)]
    results: Vec<BatchRow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BatchRow {
    file_id: Option<String>,
    success: Option<bool>,
    err_code: Option<String>,
    src_file: Option<PersonalEntry>,
}

impl BatchRow {
    fn checked(self) -> Result<PersonalEntry, ClientError> {
        if self.success == Some(false)
            || self.err_code.as_deref().is_some_and(|code| code != "0000")
        {
            return Err(api_error(
                "批量查询中有条目失败".into(),
                self.err_code.as_deref(),
            ));
        }
        let node = self
            .src_file
            .ok_or_else(|| ClientError::api("批量查询缺少条目详情".into()))?;
        if self.file_id.is_some() && self.file_id != node.file_id {
            return Err(ClientError::entry_changed("批量查询的条目标识不一致"));
        }
        Ok(node)
    }
}

fn limit(message: &str) -> ClientError {
    ClientError::new(ClientErrorDetail::LookupLimitExceeded(message.into()))
}

impl PersonalClient<'_> {
    async fn fetch_nodes(
        &self,
        ids: &[impl serde::Serialize + Sync],
    ) -> Result<Vec<PersonalEntry>, ClientError> {
        if let [id] = ids {
            let response: LookupResponse<PersonalEntry> = self
                .request(protocol::GET_FILE, &json!({"fileId":id}))
                .await?;
            return Ok(vec![response.checked()?]);
        }
        let response: LookupResponse<Batch> = self
            .request(protocol::BATCH_GET_FILES, &json!({"fileIds":ids}))
            .await?;
        response
            .checked()?
            .results
            .into_iter()
            .map(BatchRow::checked)
            .collect()
    }

    /// 仅核对当前对象和父目录，不沿父链反查，不列同级条目。
    pub(crate) async fn detail_in(
        &self,
        parent: &str,
        id: &str,
    ) -> Result<PersonalEntry, ClientError> {
        self.details_in(parent, &[id])
            .await?
            .pop()
            .ok_or_else(|| ClientError::api("云端未返回条目详情".into()))
    }

    /// 按 ID 集合校验响应，拒绝缺项、重复、错配和移出父目录的条目。
    pub(crate) async fn details_in(
        &self,
        parent: &str,
        ids: &[&str],
    ) -> Result<Vec<PersonalEntry>, ClientError> {
        let mut missing: HashSet<_> = ids.iter().copied().collect();
        if missing.len() != ids.len() || ids.is_empty() || ids.len() > BATCH_SIZE {
            return Err(ClientError::entry_changed("待复核的条目标识重复或数量无效"));
        }
        let items = self.fetch_nodes(ids).await?;
        for item in &items {
            if !missing.remove(item.validate(false)?) || item.parent()? != parent {
                return Err(ClientError::entry_changed("云端条目标识或父目录已变化"));
            }
        }
        if !missing.is_empty() {
            return Err(ClientError::api("云端未返回全部请求条目".into()));
        }
        Ok(items)
    }

    pub(crate) async fn locate(&self, id: &str) -> Result<(String, PersonalEntry), ClientError> {
        self.locate_ids(HashSet::from([id]))
            .await?
            .remove(id)
            .ok_or_else(|| ClientError::api("未能还原云端路径".into()))
    }

    pub(crate) async fn locate_ids(
        &self,
        wanted: HashSet<&str>,
    ) -> Result<HashMap<String, (String, PersonalEntry)>, ClientError> {
        let mut nodes = HashMap::new();
        let mut pending: BTreeSet<String> = wanted.iter().map(|s| s.to_string()).collect();
        let mut depth = 0;
        while !pending.is_empty() {
            if depth >= MAX_DEPTH {
                return Err(limit("目录层级过深"));
            }
            if nodes.len() + pending.len() > MAX_ENTRIES {
                return Err(limit("路径查询条目超过安全上限 100000"));
            }
            depth += 1;
            let layer: Vec<_> = std::mem::take(&mut pending).into_iter().collect();
            for ids in layer.chunks(BATCH_SIZE) {
                // 批量结果可能乱序。必须逐个匹配本批 ID，不能将缺项当作不存在。
                let mut missing: HashSet<_> = ids.iter().map(String::as_str).collect();
                for node in self.fetch_nodes(ids).await? {
                    let id = node.validate(depth > 1)?;
                    if !missing.remove(id) {
                        return Err(ClientError::entry_changed(
                            "云端返回了重复或非预期的条目标识",
                        ));
                    }
                    if node.parent()? != ROOT_FILE_ID {
                        pending.insert(node.parent()?.to_owned());
                    }
                    nodes.insert(id.to_owned(), node);
                }
                if !missing.is_empty() {
                    return Err(ClientError::api("云端未返回全部请求条目".into()));
                }
            }
            pending.retain(|id| !nodes.contains_key(id));
        }

        let mut paths = HashMap::with_capacity(wanted.len());
        for id in wanted {
            let path = resolve_path(id, &nodes)?;
            paths.insert(id.to_owned(), (path, nodes[id].clone()));
        }
        Ok(paths)
    }
}

// 源与父目录可能在同一批中，仍须按每条完整链检查类型、环和深度。
fn resolve_path<'a>(
    id: &'a str,
    nodes: &'a HashMap<String, PersonalEntry>,
) -> Result<String, ClientError> {
    let mut current = id;
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    while current != ROOT_FILE_ID {
        if !seen.insert(current) {
            return Err(limit("父目录链存在循环"));
        }
        if chain.len() >= MAX_DEPTH {
            return Err(limit("目录层级过深"));
        }
        let node = nodes
            .get(current)
            .ok_or_else(|| ClientError::api("父目录链不完整".into()))?;
        if !chain.is_empty() && !node.is_folder() {
            return Err(ClientError::api("云端父条目不是目录".into()));
        }
        chain.push(node.name()?);
        current = node.parent()?;
    }
    chain.reverse();
    Ok(format!("/{}", chain.join("/")))
}
