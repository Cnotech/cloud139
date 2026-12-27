//! 仅由显式的高成本路径查找接口调用。
use super::client::PersonalClient;
use super::listing::{DirectoryCursor, ListPageOptions};
use crate::error::{ClientError, invalid};
use crate::protocol;
use crate::utils::remote_path;
use std::collections::{HashSet, VecDeque};

impl PersonalClient<'_> {
    pub(crate) async fn locate(&self, wanted: &str) -> Result<String, ClientError> {
        let mut queue = VecDeque::from([(String::from("/"), String::from("/"), 0usize)]);
        let mut seen = HashSet::from([String::from("/")]);
        let mut count = 0;
        while let Some((path, parent_id, depth)) = queue.pop_front() {
            if depth > 256 {
                return Err(ClientError::new(
                    crate::ClientErrorDetail::LookupLimitExceeded("目录层级过深".into()),
                ));
            }
            let mut cursor = DirectoryCursor::default();
            while let Some(page) = cursor
                .next_page(self, &parent_id, ListPageOptions::default())
                .await?
            {
                for item in page {
                    count += 1;
                    if count > 100_000 {
                        return Err(ClientError::new(
                            crate::ClientErrorDetail::LookupLimitExceeded(
                                "目录条目超过安全上限 100000".into(),
                            ),
                        ));
                    }
                    let id = item
                        .file_id
                        .as_deref()
                        .filter(|id| protocol::is_non_root_file_id(id))
                        .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
                    let hit = wanted == id;
                    if !hit && !item.is_folder() {
                        continue;
                    }
                    let name = item
                        .name
                        .as_deref()
                        .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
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
                        return Ok(child);
                    }
                }
            }
        }
        Err(ClientError::new(crate::ClientErrorDetail::FileNotFound))
    }
}
