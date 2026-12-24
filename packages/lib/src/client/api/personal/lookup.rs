//! 仅在按 ID 操作需要完整路径或条目类型时反查目录。批量操作共用一次遍历。
use super::client::PersonalClient;
use super::listing::{DirectoryCursor, ListPageOptions};
use crate::error::{ClientError, invalid};
use crate::models::list::PersonalEntry;
use crate::protocol;
use crate::utils::remote_path;
use std::collections::{HashMap, HashSet, VecDeque};

pub(crate) struct LocatedEntry {
    pub path: String,
    pub parent_id: String,
    pub item: PersonalEntry,
}

impl PersonalClient<'_> {
    pub(crate) async fn locate(&self, id: &str) -> Result<LocatedEntry, ClientError> {
        self.locate_ids(HashSet::from([id]))
            .await?
            .remove(id)
            .ok_or(ClientError::FileNotFound)
    }

    /// 协议只提供按父目录分页的查询。逐页查找，全部命中后立即停止，避免重复扫描。
    pub(crate) async fn locate_ids(
        &self,
        mut wanted: HashSet<&str>,
    ) -> Result<HashMap<String, LocatedEntry>, ClientError> {
        let mut found = HashMap::new();
        if wanted.is_empty() {
            return Ok(found);
        }
        let mut queue = VecDeque::from([(String::from("/"), String::from("/"), 0usize)]);
        let mut seen = HashSet::from([String::from("/")]);
        let mut count = 0;
        while let Some((path, parent_id, depth)) = queue.pop_front() {
            if depth > 256 {
                return Err(invalid("目录层级过深"));
            }
            let mut cursor = DirectoryCursor::default();
            while let Some(page) = cursor
                .next_page(self, &parent_id, ListPageOptions::default())
                .await?
            {
                for item in page {
                    count += 1;
                    if count > 100_000 {
                        return Err(invalid("目录条目超过安全上限 100000"));
                    }
                    let id = item
                        .file_id
                        .as_deref()
                        .filter(|id| protocol::is_non_root_file_id(id))
                        .ok_or(ClientError::InvalidFilePath)?;
                    let hit = wanted.remove(id);
                    if !hit && !item.is_folder() {
                        continue;
                    }
                    let name = item.name.as_deref().ok_or(ClientError::InvalidFilePath)?;
                    remote_path::validate_name(name)?;
                    let child = remote_path::cloud_child_path(&path, name);
                    if item.is_folder() {
                        if !seen.insert(id.to_owned()) {
                            return Err(invalid("目录循环或重复标识"));
                        }
                        queue.push_back((child.clone(), id.to_owned(), depth + 1));
                    }
                    if hit {
                        if item.file_type.is_none() {
                            return Err(ClientError::api("云端条目缺少类型".into()));
                        }
                        found.insert(
                            id.to_owned(),
                            LocatedEntry {
                                path: child,
                                parent_id: parent_id.clone(),
                                item,
                            },
                        );
                        if wanted.is_empty() {
                            return Ok(found);
                        }
                    }
                }
            }
        }
        Err(ClientError::FileNotFound)
    }
}
