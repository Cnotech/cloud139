use super::paths::{SYNC_UPLOAD_PREFIX, SYNC_UPLOAD_RANDOM_LEN, UPLOAD_BACKUP_PREFIX};
use super::remote::{SYNC_BACKOFF_SECS, SYNC_LIST_RETRY, SYNC_RETRIES, SyncCloud, remote_sha256};
use super::scan::CloudSyncFile;
use crate::client::api::personal::client::PersonalClient;
use crate::client::http::HttpClientWrapper;
use crate::config::{Config, personal::PersonalConfig};
use crate::error::ClientError;
use crate::models::list::PersonalEntry;
use crate::progress::Progress;
use crate::protocol::is_non_root_file_id;
use crate::services::directory as dirs;
use crate::services::upload::transfer::transfer_to_parent;
use crate::services::upload::{LocalUpload, log_uploaded, upload_size};
use crate::utils::retry::with_client_retries;
use crate::utils::{
    crypto::{generate_rand_str, is_sha256_hex},
    remote_path,
};
use anyhow::Context;
use std::path::Path;

pub(super) struct SyncUploadPlan<'a> {
    pub(super) rel_path: &'a str,
    pub(super) parent_id: &'a str,
    pub(super) remote_parent: &'a str,
    pub(super) file_name: &'a str,
    pub(super) replace_directory_id: Option<&'a str>,
    pub(super) hash_missing: Option<&'a mut bool>,
    pub(super) file_changed: &'a mut bool,
}

/// 先在同级目录上传一个名称唯一的临时文件，再替换目标。
pub(super) async fn upload_sync_to_parent(
    remote: &SyncCloud<'_>,
    local_path: &Path,
    plan: SyncUploadPlan<'_>,
    pb: Option<Progress>,
) -> anyhow::Result<String> {
    let SyncUploadPlan {
        parent_id,
        remote_parent,
        file_name,
        replace_directory_id,
        hash_missing,
        rel_path,
        file_changed,
    } = plan;
    let file_size = upload_size(local_path).await?;
    remote_path::validate_name(file_name)?;
    let verify_content_addressed = hash_missing.is_some() && is_sha256_hex(file_name);
    let temporary_name = format!(
        "{SYNC_UPLOAD_PREFIX}{}",
        generate_rand_str(SYNC_UPLOAD_RANDOM_LEN)
    );
    let scan = remote.scan;
    let config = remote.config;
    let client = remote.client;
    let host = scan.host.as_str();
    let personal = PersonalClient::with_host(config, host, client, SYNC_LIST_RETRY);
    let expected_id = scan.expected_id(rel_path)?;
    let expected_file = scan.file(rel_path);
    let before = remote.upload_index(&personal, parent_id).await?;
    before.check(&temporary_name, None)?;
    before.check(file_name, expected_id)?;
    if let Some(id) = expected_id {
        let item = with_client_retries(SYNC_RETRIES, SYNC_BACKOFF_SECS, || {
            personal.detail_in(parent_id, id)
        })
        .await?;
        check_destination(&[item], file_name, expected_id, expected_file)?;
    }
    if hash_missing.is_some() {
        // 写临时文件是不可逆操作：紧贴传输做一次 fresh 的绝对路径 → 目录 ID 确认。
        // 缓存只能证明子项未变，不能证明父目录仍在原路径（包括本轮新建的目录）。
        dirs::confirm_directory(
            &personal.with_listing_retry(SYNC_LIST_RETRY),
            remote_parent,
            parent_id,
        )
        .await?;
    }
    remote.checks.confirm(rel_path)?;
    let uploaded = transfer_to_parent(
        &personal,
        LocalUpload::uncached(local_path),
        parent_id,
        &temporary_name,
        file_size,
        pb.clone(),
    )
    .await
    .with_context(|| {
        format!("同步上传 {file_name} 失败，旧条目未替换；临时名称 {temporary_name}")
    })?;
    let saved_name = uploaded.name.as_deref().unwrap_or(&temporary_name);
    // 本地源文件可能在前置校验后变化。发布前再次校验上传初始化和远端验证
    // 共用的哈希，确保实际上传内容符合目标文件名。
    if verify_content_addressed {
        anyhow::ensure!(
            uploaded.sha256.eq_ignore_ascii_case(file_name),
            "内容寻址对象 {file_name} 的上传内容哈希 {} 与文件名不一致；临时名称 {saved_name}，旧条目未替换",
            uploaded.sha256
        );
    }
    let promote = async {
        let id = uploaded.id.as_str();
        if before.ids.contains(id) {
            anyhow::bail!("临时文件 ID 已存在，旧条目未替换");
        }
        let mut files =
            confirm_uploaded_name(&personal, parent_id, id, saved_name, expected_id).await?;
        check_destination(&files, file_name, expected_id, expected_file)?;
        if let Some(hash_missing) = hash_missing {
            let item = files
                .iter()
                .find(|item| {
                    item.file_id.as_deref() == Some(id) && item.name.as_deref() == Some(saved_name)
                })
                .context("找不到已确认的临时文件")?;
            let remote = CloudSyncFile::from(item);
            if remote.size.is_some_and(|size| size != uploaded.size) {
                anyhow::bail!("上传后校验失败：临时文件大小不一致");
            }
            let digest = remote_sha256(
                config,
                client,
                host,
                &remote,
                Some(uploaded.size),
                hash_missing,
            )
            .await?;
            if digest != uploaded.sha256 {
                anyhow::bail!("上传后校验失败：临时文件 SHA-256 不一致");
            }
            if remote.sha256.is_none() {
                files = confirm_uploaded_name(&personal, parent_id, id, saved_name, expected_id)
                    .await?;
                check_destination(&files, file_name, expected_id, expected_file)?;
            }
        }
        let listing = personal.with_listing_retry(SYNC_LIST_RETRY);
        if let Some(dir_id) = replace_directory_id {
            scan.confirm_subtree(&listing, rel_path, dir_id).await?;
            files =
                confirm_uploaded_name(&personal, parent_id, id, saved_name, expected_id).await?;
            check_destination(&files, file_name, expected_id, expected_file)?;
        }
        dirs::confirm_directory(&listing, remote_parent, parent_id).await?;
        remote.checks.confirm(rel_path)?;
        let current = crate::download::FileVersion::read(local_path).await?;
        remote.checks.confirm(rel_path)?;
        if hex::encode(current.sha256()) != uploaded.sha256.to_ascii_lowercase() {
            return Err(ClientError::new(crate::ClientErrorDetail::FileChanging).into());
        }
        let installed = install_uploaded_file(
            &personal,
            parent_id,
            id,
            file_name,
            &files,
            replace_directory_id,
            file_changed,
        )
        .await?;
        log_uploaded(&installed);
        Ok(id.to_owned())
    }
    .await
    .with_context(|| format!("临时名称 {saved_name}，替换 {file_name} 未完成"))?;
    Ok(promote)
}

fn check_destination(
    files: &[PersonalEntry],
    name: &str,
    expected_id: Option<&str>,
    expected_file: Option<&CloudSyncFile>,
) -> anyhow::Result<()> {
    let mut matches = files
        .iter()
        .filter(|item| item.name.as_deref() == Some(name));
    let unchanged = match (matches.next(), expected_id) {
        (None, None) => true,
        (Some(item), Some(id)) => {
            item.file_id.as_deref() == Some(id)
                && matches.next().is_none()
                && expected_file.map_or_else(
                    || item.is_folder(),
                    |file| !item.is_folder() && CloudSyncFile::from(item) == *file,
                )
        }
        _ => false,
    };
    anyhow::ensure!(
        unchanged,
        ClientError::new(crate::ClientErrorDetail::EntryChanged(format!(
            "目标 {name} 在扫描后发生变化"
        )))
    );
    Ok(())
}

async fn install_uploaded_file(
    personal: &PersonalClient<'_>,
    parent_file_id: &str,
    file_id: &str,
    file_name: &str,
    files: &[PersonalEntry],
    replace_directory_id: Option<&str>,
    file_changed: &mut bool,
) -> Result<String, ClientError> {
    let saved_name = files
        .iter()
        .find(|item| item.file_id.as_deref() == Some(file_id) && !item.is_folder())
        .and_then(|item| item.name.as_deref())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| {
            ClientError::new(crate::ClientErrorDetail::Api(
                "分片上传已提交，但无法确认新文件名称".into(),
            ))
        })?;
    if saved_name == file_name {
        *file_changed = true;
        return Ok(saved_name.to_owned());
    }

    let mut conflicts = files
        .iter()
        .filter(|item| item.name.as_deref() == Some(file_name));
    let old_file = conflicts.next();
    if let Some(item) = old_file {
        let old_id = item
            .file_id
            .as_deref()
            .filter(|id| is_non_root_file_id(id) && *id != file_id)
            .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
        if conflicts.next().is_some() || item.is_folder().then_some(old_id) != replace_directory_id
        {
            return Err(ClientError::api(format!(
                "同名条目无法安全替换，新文件保存在 {saved_name}"
            )));
        }
        let backup_name = format!("{UPLOAD_BACKUP_PREFIX}{}", generate_rand_str(20));
        personal
            .rename(old_id, &backup_name)
            .await
            .map_err(|error| {
                error.context(format!("无法为旧文件保留备份，新文件保存在 {saved_name}"))
            })?;
        personal.rename(file_id, file_name).await.map_err(|error| {
            error.context(format!(
                "无法重命名新文件；旧文件保留为 {backup_name}，请检查新文件 {saved_name}"
            ))
        })?;
        let published =
            confirm_uploaded_name(personal, parent_file_id, file_id, file_name, Some(old_id))
                .await
                .map_err(|error| {
                    error.context(format!(
                        "无法确认新文件名称；旧文件备份 {backup_name} 未删除"
                    ))
                })?;
        *file_changed = true;
        if !published.iter().any(|entry| {
            entry.name.as_deref() == Some(&backup_name)
                && entry.file_id.as_deref() == Some(old_id)
                && entry.is_folder() == item.is_folder()
        }) {
            return Err(ClientError::entry_changed(format!(
                "旧文件备份 {backup_name} 已变更，停止回收"
            )));
        }
        personal.trash(old_id).await.map_err(|error| {
            error.context(format!(
                "新文件已重命名为 {file_name}，但旧文件备份 {backup_name} 未确认移到回收站"
            ))
        })?;
    } else {
        personal.rename(file_id, file_name).await?;
        confirm_uploaded_name(personal, parent_file_id, file_id, file_name, None).await?;
        *file_changed = true;
    }
    Ok(file_name.to_owned())
}

async fn confirm_uploaded_name(
    personal: &PersonalClient<'_>,
    parent_id: &str,
    file_id: &str,
    name: &str,
    previous: Option<&str>,
) -> Result<Vec<PersonalEntry>, ClientError> {
    let ids = [file_id, previous.unwrap_or_default()];
    let ids = &ids[..1 + usize::from(previous.is_some())];
    for attempt in 0..5 {
        // 新文件和旧目标可能乱序返回。刚上传时详情可能暂时不可见，只重试读取。
        let result = with_client_retries(SYNC_RETRIES, SYNC_BACKOFF_SECS, || {
            personal.details_in(parent_id, ids)
        })
        .await;
        match result {
            Ok(files) => {
                if files.iter().any(|item| {
                    item.file_id.as_deref() == Some(file_id)
                        && item.name.as_deref() == Some(name)
                        && !item.is_folder()
                }) {
                    return Ok(files);
                }
            }
            Err(error) if attempt < 4 && error.api_code() == Some("04000010") => {}
            Err(error) => return Err(error.context(format!("无法确认新文件 {name} 的身份"))),
        }
        if attempt < 4 {
            tokio::time::sleep(tokio::time::Duration::from_millis(250)).await;
        }
    }
    Err(ClientError::api(format!("无法确认新文件 {name} 的身份")))
}

pub(in crate::services) async fn replace_confirmed_file(
    config: PersonalConfig<&Config>,
    client: &HttpClientWrapper,
    source: LocalUpload<'_>,
    target: &str,
    expected_id: &str,
    expected_sha: &str,
    pb: Option<Progress>,
) -> Result<String, ClientError> {
    let target = remote_path::normalize(target)?;
    let (directory, name) = target
        .rsplit_once('/')
        .ok_or(ClientError::new(crate::ClientErrorDetail::InvalidFilePath))?;
    let directory = if directory.is_empty() { "/" } else { directory };
    remote_path::validate_name(name)?;
    let personal = PersonalClient::connect(config, client, SYNC_LIST_RETRY).await?;
    let parent = dirs::directory_with_listing(&personal, directory).await?;
    let old_matches = |items: &[PersonalEntry]| {
        let mut matches = items
            .iter()
            .filter(|item| item.name.as_deref() == Some(name));
        matches.next().is_some_and(|item| {
            item.file_id.as_deref() == Some(expected_id)
                && !item.is_folder()
                && item.content_sha256().as_deref() == Some(expected_sha)
        }) && matches.next().is_none()
    };
    let temporary = format!(
        "{SYNC_UPLOAD_PREFIX}{}",
        generate_rand_str(SYNC_UPLOAD_RANDOM_LEN)
    );
    let before = personal.list_files(&parent).await?;
    if !old_matches(&before)
        || before
            .iter()
            .any(|item| item.name.as_deref() == Some(&temporary))
    {
        return Err(ClientError::new(crate::ClientErrorDetail::EntryChanged(
            "云端替换目标身份或内容已变化".into(),
        )));
    }
    let size = upload_size(source.path).await?;
    let path = source.path;
    let stamp = super::LocalStamp::inspect(path, false, 0)?;
    let uploaded = transfer_to_parent(&personal, source, &parent, &temporary, size, pb).await?;
    let staged = uploaded.name.as_deref().unwrap_or(&temporary);
    let files =
        confirm_uploaded_name(&personal, &parent, &uploaded.id, staged, Some(expected_id)).await?;
    if !old_matches(&files)
        || before
            .iter()
            .any(|item| item.file_id.as_ref() == Some(&uploaded.id))
    {
        return Err(ClientError::new(crate::ClientErrorDetail::EntryChanged(
            "云端替换目标已变化，临时文件已保留".into(),
        )));
    }
    dirs::confirm_directory(&personal, directory, &parent)
        .await
        .map_err(ClientError::from_anyhow)?;
    if hex::encode(stamp.version(path, false).await?.sha256())
        != uploaded.sha256.to_ascii_lowercase()
    {
        return Err(ClientError::new(crate::ClientErrorDetail::FileChanging));
    }
    let mut changed = false;
    let installed = install_uploaded_file(
        &personal,
        &parent,
        &uploaded.id,
        name,
        &files,
        None,
        &mut changed,
    )
    .await?;
    Ok(remote_path::cloud_child_path(directory, &installed))
}

#[cfg(test)]
mod tests {
    use super::install_uploaded_file;
    use crate::client::api::personal::client::{ListingRetry, PersonalClient};
    use crate::client::http::HttpClientWrapper;
    use crate::config::personal::PersonalConfig;
    use httpmock::prelude::*;
    use serde_json::json;

    #[tokio::test]
    async fn acknowledged_but_unconfirmed_rename_never_trashes_backup() {
        let server = MockServer::start();
        let config = crate::config::Config {
            personal_cloud_host: Some(server.base_url()),
            ..Default::default()
        };
        let list = server.mock(|when, then| {
            when.method(POST).path("/file/list");
            then.json_body(json!({"success":true,"data":{"items":[
                {"fileId":"old","name":"report.txt","type":"file"},
                {"fileId":"new","name":"temporary.txt","type":"file"}
            ]}}));
        });
        let details = server.mock(|when, then| {
            when.method(POST).path("/file/batchGet").json_body(json!({"fileIds":["new","old"]}));
            then.json_body(json!({"success":true,"data":{"batchFileResults":[
                {"fileId":"old","errCode":"0000","srcFile":{"fileId":"old","parentFileId":"/","name":"report.txt","type":"file"}},
                {"fileId":"new","errCode":"0000","srcFile":{"fileId":"new","parentFileId":"/","name":"temporary.txt","type":"file"}}
            ]}}));
        });
        let rename = server.mock(|when, then| {
            when.path("/file/update");
            then.json_body(json!({"success":true}));
        });
        let trash = server.mock(|when, then| {
            when.path("/recyclebin/batchTrash");
            then.json_body(json!({"success":true}));
        });
        let client = HttpClientWrapper::new().unwrap();
        let personal = PersonalClient::with_host(
            PersonalConfig::new(&config).unwrap(),
            server.base_url(),
            &client,
            ListingRetry::None,
        );
        let files = personal.list_files("/").await.unwrap();
        let mut file_changed = false;
        let error = install_uploaded_file(
            &personal,
            "/",
            "new",
            "report.txt",
            &files,
            None,
            &mut file_changed,
        )
        .await
        .unwrap_err();
        assert!(!file_changed);
        assert!(error.to_string().contains("未删除"));
        assert!(error.to_string().contains(".cloud139-backup-"));
        list.assert_calls(1);
        details.assert_calls(5);
        rename.assert_calls(2);
        trash.assert_calls(0);
    }

    #[tokio::test]
    async fn failed_upload_conflict_renames_do_not_trash_existing_file() {
        for fail_backup in [true, false] {
            let server = MockServer::start();
            let config = crate::config::Config {
                authorization: "fictional".into(),
                account: "13800138000".into(),
                personal_cloud_host: Some(server.base_url()),
                ..Default::default()
            };
            let listing = server.mock(|when, then| {
                when.method(POST).path("/file/list");
                then.json_body(json!({"success":true,"data":{"items":[
                    {"name":"report.txt","fileId":"old","type":"file"},
                    {"name":"report-copy.txt","fileId":"new","type":"file"}
                ]}}));
            });
            let backup = server.mock(|when, then| {
                when.method(POST)
                    .path("/file/update")
                    .json_body_includes(r#"{"fileId":"old"}"#);
                then.json_body(json!({"success":!fail_backup}));
            });
            let rename = server.mock(|when, then| {
                when.method(POST)
                    .path("/file/update")
                    .json_body_includes(r#"{"fileId":"new","name":"report.txt"}"#);
                then.json_body(json!({"success":false,"message":"rename rejected"}));
            });
            let trash = server.mock(|when, then| {
                when.method(POST).path("/recyclebin/batchTrash");
                then.json_body(json!({"success":true}));
            });
            let client = HttpClientWrapper::new().unwrap();
            let personal = PersonalClient::with_host(
                PersonalConfig::new(&config).unwrap(),
                server.base_url(),
                &client,
                ListingRetry::None,
            );
            let files = personal.list_files("/").await.unwrap();
            let mut file_changed = false;
            let result = install_uploaded_file(
                &personal,
                "/",
                "new",
                "report.txt",
                &files,
                None,
                &mut file_changed,
            )
            .await;
            assert!(!file_changed);
            let message = result.unwrap_err().to_string();
            assert!(message.contains("report-copy.txt"));
            if !fail_backup {
                assert!(message.contains(".cloud139-backup-"));
            }
            listing.assert_calls(1);
            backup.assert_calls(1);
            rename.assert_calls(usize::from(!fail_backup));
            trash.assert_calls(0);
        }
    }
}
