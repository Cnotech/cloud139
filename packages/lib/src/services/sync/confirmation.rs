//! 同步发布只发送一次改名，回执与实际落点分开核验。
use super::remote::{SYNC_BACKOFF_SECS, SYNC_RETRIES};
use crate::client::api::personal::client::PersonalClient;
use crate::error::ClientError;
use crate::models::list::{PersonalEntry, PersonalEntryKind};
use crate::utils::{remote_path, retry::with_client_retries};
use futures_util::TryStreamExt;
use std::time::Duration;

fn check_receipt(
    item: &PersonalEntry,
    parent: &str,
    id: &str,
    name: &str,
    folder: bool,
) -> Result<bool, ClientError> {
    let id_ok = item.file_id.as_deref() == Some(id);
    let parent_ok = item.parent_id.as_deref() == Some(parent);
    let type_ok = item.file_type.is_some() && item.is_folder() == folder;
    let name_ok = item.name.as_deref() == Some(name);
    crate::debug!(
        "核对同步改名回执 target={name:?} id_match={id_ok} parent_match={parent_ok} type_match={type_ok} name_match={name_ok}"
    );
    if (item.file_id.is_some() && !id_ok)
        || (item.parent_id.is_some() && !parent_ok)
        || (item.file_type.is_some() && !type_ok)
    {
        return Err(ClientError::entry_changed("改名回执的文件标识、父目录或类型不符").uncertain());
    }
    Ok(id_ok && parent_ok && type_ok && name_ok)
}

pub(super) async fn rename_backup(
    personal: &PersonalClient<'_>,
    parent: &str,
    id: &str,
    backup: &str,
    folder: bool,
) -> Result<(), ClientError> {
    if let Some(item) = personal.rename(id, backup).await?
        && check_receipt(&item, parent, id, backup, folder)?
    {
        return Ok(());
    }
    // 备份回执不完整或名称不同，确认旧条目已移开后才能发布。
    let actual = personal
        .detail_in(parent, id)
        .await
        .map_err(ClientError::uncertain)?;
    if actual.name.as_deref() != Some(backup) || actual.is_folder() != folder {
        return Err(ClientError::entry_changed("旧条目未确认改为备份名称，停止发布").uncertain());
    }
    Ok(())
}

pub(super) async fn publish_file(
    personal: &PersonalClient<'_>,
    parent: &str,
    id: &str,
    staged: &str,
    target: &str,
    previous: Option<&str>,
) -> Result<Vec<PersonalEntry>, ClientError> {
    let receipt = match personal.rename(id, target).await? {
        Some(item) => {
            if check_receipt(&item, parent, id, target, false)? {
                "改名回执匹配"
            } else if item.name.as_deref() == Some(staged) {
                "改名回执仍为临时名称"
            } else if item.name.as_deref().is_some_and(|name| name != target) {
                "改名回执为其他名称"
            } else {
                "改名回执不完整"
            }
        }
        None => "改名未返回条目",
    };
    confirm_name(personal, parent, id, target, previous, Some(staged))
        .await
        .map_err(|error| error.context(receipt).uncertain())
}

pub(super) async fn confirm_uploaded_name(
    personal: &PersonalClient<'_>,
    parent: &str,
    id: &str,
    name: &str,
    previous: Option<&str>,
) -> Result<Vec<PersonalEntry>, ClientError> {
    confirm_name(personal, parent, id, name, previous, None).await
}

async fn confirm_name(
    personal: &PersonalClient<'_>,
    parent: &str,
    id: &str,
    name: &str,
    previous: Option<&str>,
    staged: Option<&str>,
) -> Result<Vec<PersonalEntry>, ClientError> {
    let ids = [id, previous.unwrap_or_default()];
    let ids = &ids[..1 + usize::from(previous.is_some())];
    let delays: &[u64] = if staged.is_some() {
        &[250, 500, 1000, 2000, 4000]
    } else {
        &[250; 4]
    };
    let mut retry = 0;
    loop {
        // 详情可能乱序返回。按 ID 匹配，绝不重放创建、改名或回收。
        let result = with_client_retries(SYNC_RETRIES, SYNC_BACKOFF_SECS, || {
            personal.details_in(parent, ids)
        })
        .await;
        let error = match result {
            Ok(files) => {
                let item = files
                    .iter()
                    .find(|item| item.file_id.as_deref() == Some(id))
                    .ok_or_else(|| ClientError::entry_changed("未找到新文件标识"))?;
                if item.file_type != Some(PersonalEntryKind::File) {
                    return Err(ClientError::entry_changed("新文件类型已改变"));
                }
                if item.name.as_deref() == Some(name) {
                    return Ok(files);
                }
                crate::debug!(
                    "同步文件名称暂未匹配 target={name:?} after_rename={} retry={retry} staged_match={}",
                    staged.is_some(),
                    staged.is_some() && item.name.as_deref() == staged
                );
                ClientError::api(format!(
                    "详情中的名称仍为 {}",
                    item.name.as_deref().unwrap_or_default()
                ))
            }
            Err(error) if error.api_code() == Some("04000010") => error,
            Err(error) => return Err(error.context(format!("无法确认新文件 {name} 的身份"))),
        };
        if let Some(&ms) = delays.get(retry) {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            retry += 1;
            continue;
        }
        let mut error = error
            .retried(retry as u32)
            .context(format!("无法确认新文件 {name} 的身份"));
        if let Some(staged) = staged {
            // 详情与目录可能各自滞后。目录只辅助定位，不凭单侧列表触发清理或回收备份。
            let reason = inspect_parent(personal, parent, id, staged, name)
                .await
                .unwrap_or_else(|_| "未能读取父目录，请核对临时文件与目标文件".into());
            error = error.context(reason);
        }
        return Err(error);
    }
}

async fn inspect_parent(
    personal: &PersonalClient<'_>,
    parent: &str,
    id: &str,
    staged: &str,
    target: &str,
) -> Result<String, ClientError> {
    let pages = personal.pages(parent, Default::default());
    tokio::pin!(pages);
    let mut found = None;
    let mut occupied = false;
    while let Some(items) = pages.try_next().await? {
        for item in items {
            if item.file_id.as_deref() == Some(id) {
                if found.is_some()
                    || item.file_type != Some(PersonalEntryKind::File)
                    || item.parent_id.as_deref().is_some_and(|p| p != parent)
                {
                    return Ok("父目录中的新文件标识重复或类型、位置不符".into());
                }
                let name = item.name.unwrap_or_default();
                remote_path::validate_name(&name)?;
                found = Some(name);
            } else if item.name.as_deref() == Some(target) {
                occupied = true;
            }
        }
    }
    crate::debug!(
        "核对同步发布目录 target={target:?} found={} target_occupied={occupied} target_match={} staged_match={}",
        found.is_some(),
        found.as_deref() == Some(target),
        found.as_deref() == Some(staged)
    );
    let location = match found.as_deref() {
        Some(actual) if actual == staged => format!("父目录仍显示临时文件 {staged}"),
        Some(actual) if actual == target => format!("父目录已显示目标名 {target}，详情未确认"),
        Some(actual) => format!("父目录显示新文件实际名称为 {actual}"),
        None => "父目录中未找到新文件标识".into(),
    };
    Ok(if occupied {
        format!("{location}，目标名 {target} 已被其他条目占用，请核对后处理")
    } else {
        format!("{location}，请核对云端文件后再同步")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::api::personal::client::ListingRetry;
    use crate::client::http::HttpClientWrapper;
    use crate::config::{Config, personal::PersonalConfig};
    use httpmock::prelude::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn publication_waits_for_late_details_without_repeating_rename() {
        let server = MockServer::start();
        let config = Config::default();
        let http = HttpClientWrapper::new().unwrap();
        let personal = PersonalClient::with_host(
            PersonalConfig::new(&config).unwrap(),
            server.base_url(),
            &http,
            ListingRetry::None,
        );
        let rename = server.mock(|when, then| {
            when.path("/file/update");
            then.json_body(json!({"success":true,"data":{
                "fileId":"new","parentFileId":"/","type":"file","name":"temp"
            }}));
        });
        let details = server.mock(|when, then| {
            when.path("/file/get");
            let calls = AtomicUsize::new(0);
            then.respond_with(move |_| {
                let name = if calls.fetch_add(1, Ordering::Relaxed) < 5 {
                    "temp"
                } else {
                    "06.bin"
                };
                let body = json!({"success":true,"data":{
                    "fileId":"new","parentFileId":"/","type":"file","name":name
                }});
                httpmock::HttpMockResponse::builder()
                    .status(200)
                    .body(body.to_string())
                    .build()
            });
        });
        let list = server.mock(|when, then| {
            when.path("/file/list");
            then.status(500);
        });
        let files = publish_file(&personal, "/", "new", "temp", "06.bin", None)
            .await
            .unwrap();
        assert_eq!(files[0].name.as_deref(), Some("06.bin"));
        rename.assert_calls(1);
        details.assert_calls(6);
        list.assert_calls(0);
    }

    #[tokio::test]
    async fn mismatched_receipt_identity_stops_publication() {
        for (field, value) in [
            ("fileId", "wrong"),
            ("parentFileId", "moved"),
            ("type", "folder"),
        ] {
            let server = MockServer::start();
            let config = Config::default();
            let http = HttpClientWrapper::new().unwrap();
            let personal = PersonalClient::with_host(
                PersonalConfig::new(&config).unwrap(),
                server.base_url(),
                &http,
                ListingRetry::None,
            );
            let update = server.mock(|when, then| {
                when.path("/file/update");
                let mut item =
                    json!({"fileId":"new","parentFileId":"/","type":"file","name":"06.bin"});
                item[field] = json!(value);
                then.json_body(json!({"success":true,"data":item}));
            });
            let error = publish_file(&personal, "/", "new", "temp", "06.bin", None)
                .await
                .unwrap_err();
            assert!(error.outcome_unknown());
            assert!(error.to_string().contains("改名回执"));
            update.assert_calls(1);
        }
    }

    #[tokio::test]
    async fn missing_backup_receipt_requires_confirmed_name_before_publishing() {
        let server = MockServer::start();
        let config = Config::default();
        let http = HttpClientWrapper::new().unwrap();
        let personal = PersonalClient::with_host(
            PersonalConfig::new(&config).unwrap(),
            server.base_url(),
            &http,
            ListingRetry::None,
        );
        let update = server.mock(|when, then| {
            when.path("/file/update");
            then.json_body(json!({"success":true}));
        });
        let details = server.mock(|when, then| {
            when.path("/file/get");
            then.json_body(json!({"success":true,"data":{
                "fileId":"old","parentFileId":"/","type":"file","name":"06.bin"
            }}));
        });
        let error = rename_backup(&personal, "/", "old", "backup", false)
            .await
            .unwrap_err();
        assert!(error.outcome_unknown());
        update.assert_calls(1);
        details.assert_calls(1);
    }
}
