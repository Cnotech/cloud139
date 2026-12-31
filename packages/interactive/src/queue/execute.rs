use super::journal::{BatchItem, Event, Receipt, Step as Effect};
use super::{
    Progress, Queue, Work, plan,
    record::{control, evidence, record, writable},
    recover::{Recovery, recover},
};
use crate::store::InvalidRecord;
use crate::{
    protocol::Operation,
    sync::trace::{SyncPhase, trace_sync},
};
use anyhow::{Context, Result, bail, ensure};
use cloud139::{
    ClientError, Cloud139, ConflictPolicy, EntryRef, PersonalDrive,
    download::{DownloadConflict, DownloadOptions, FileVersion},
    progress::TransferProgress,
    remove::RemoveOptions,
    upload::{RemoteFileVersion, UploadConflict, UploadOptions},
};
use rusqlite::{OptionalExtension, params};
use std::{
    path::Path,
    sync::{Arc, atomic::Ordering},
};

impl TransferProgress for Progress {
    fn reset(&self) {
        self.0.store(0, Ordering::Relaxed);
    }
    fn set_length(&self, _: u64) {}
    fn inc(&self, bytes: u64) {
        self.0.fetch_add(bytes, Ordering::Relaxed);
    }
    fn set_position(&self, bytes: u64) {
        self.0.store(bytes, Ordering::Relaxed);
    }
    fn finish(&self) {}
    fn fail(&self) {}
}

pub(super) async fn run(
    queue: &Queue,
    account: &str,
    cloud: Cloud139,
    work: &Work,
    progress: Arc<Progress>,
) {
    let mut delay = None;
    let upload = matches!(work.step.op, Operation::Upload);
    let (state, detail, actual) = if work.state == "checking" {
        match tokio::time::timeout(
            std::time::Duration::from_secs(15),
            recover(queue, account, cloud.personal(), work),
        )
        .await
        {
            Ok(Ok(Recovery::Done(actual))) => ("done", "已通过只读核查确认", actual),
            Ok(Ok(Recovery::Failed)) => ("failed", "只读核查确认该项失败", None),
            Ok(Ok(Recovery::Unknown)) => ("unknown", "证据不足，未重复写入", None),
            Ok(Err(error)) if error.is::<InvalidRecord>() => {
                ("unknown", InvalidRecord::EVIDENCE.0, None)
            }
            _ => ("unknown", "核查暂不可用，未重复写入", None),
        }
    } else {
        let managed = cloud
            .clone()
            .with_progress(move |_, _| Some(progress.clone()));
        let callback_queue = queue.clone();
        let callback_account = account.to_owned();
        let callback_work = work.clone();
        let managed = managed.with_managed_execution(move |event| {
            record(
                &callback_queue,
                &callback_account,
                &callback_work,
                event.try_into()?,
            )
            .map_err(|_| {
                ClientError::new(cloud139::ClientErrorDetail::Other(
                    "写入未获许可或结果持久化失败".into(),
                ))
            })
        });
        let operation = execute(queue, account, managed.personal(), work);
        let result = if work.rule.is_some() {
            trace_sync(SyncPhase::Execute, upload, operation).await
        } else {
            operation.await
        };
        match result {
            Ok(actual) => ("done", "已完成", actual),
            Err(error) => match evidence(queue, account, work) {
                Err(e) if e.is::<InvalidRecord>() => ("unknown", InvalidRecord::EVIDENCE.0, None),
                Err(_) => ("recheck", "无法读取写入证据，等待只读核查", None),
                Ok(records) if work.step.decision != crate::protocol::Decision::Overwrite && records.last().is_some_and(|(_, receipts)|
                    receipts.iter().any(|receipt| matches!(receipt, Receipt::BatchResults(results) if results.iter().all(|result| *result == BatchItem::Failed)))) =>
                    ("failed", "云端确认操作失败", None),
                Ok(records) if !records.is_empty() =>
                    ("recheck", "已保存写入意图，等待只读核查", None),
                _ => match control(queue, account, work).as_deref() {
                    Ok("pause") => ("paused", "已暂停", None),
                    Ok("cancel") => ("cancelled", "已取消", None),
                    _ if !queue.accepting(account) => ("waiting", "等待有效账号", None),
                    _ if work.step.shared => ("failed","分享授权失效、来源或目标发生变化，或传输失败，请重新打开分享核对",None),
                    _ => {
                        if work.rule.is_some()
                            && let Some(d) = error
                                .downcast_ref::<ClientError>()
                                .and_then(crate::sync::stability::Delay::from_error)
                        {
                            delay = Some(d);
                            ("deferred", d.reason(), None)
                        } else {
                            ("failed", "执行失败，未检测到待核查写入，请核实源和目标", None)
                        }
                    }
                }
            },
        }
    };
    let detail = if state == "done" && work.step.op == Operation::Restore && actual.is_none() {
        "已还原，实际位置未知"
    } else {
        detail
    };
    let baseline = if state == "done" && work.rule.is_some() {
        trace_sync(
            SyncPhase::Confirm,
            upload,
            crate::sync::confirmation(&queue.guard, cloud.personal(), &work.step, &actual),
        )
        .await
        .ok()
        .flatten()
    } else {
        None
    };
    let needs_baseline = work.rule.is_some()
        && !work.step.source.dir
        && !matches!(
            work.step.decision,
            crate::protocol::Decision::KeepBoth | crate::protocol::Decision::Rename(_)
        );
    let (state, detail) = if needs_baseline && baseline.is_none() && state == "done" {
        ("skipped", "目标端已变化或证据不足，请重新核实")
    } else {
        (state, detail)
    };
    let _ = queue.store.write(|tx| {
        if let (Some(d),Some(rule))=(delay,&work.rule){
            let round=work.step.local_check.as_ref().map_or(1,|c|c.rounds.saturating_add(1));
            let due=d.due(round);
            tx.execute("UPDATE items SET state='deferred',detail=?4,checks=?5,retry_at=?6,revision=revision+1 WHERE account=?1 AND job=?2 AND id=?3",
                params![account,work.job,work.id,d.reason(),round,due])?;
            tx.execute("UPDATE rules SET next_run=min(next_run,?3) WHERE account=?1 AND id=?2",params![account,rule,due])?;
            return Ok(());
        }
        if state=="unknown" && work.state=="checking" && detail != InvalidRecord::EVIDENCE.0 {
            // 释放并发名额，在数据库里保留目标占用和退避时间。到期只进入核查分支。
            tx.execute("UPDATE items SET checks=checks+1,
                state=CASE WHEN checks<2 THEN 'recheck' ELSE 'unknown' END,
                retry_at=?4+CASE WHEN checks=0 THEN 1 ELSE 4 END,
                detail=CASE WHEN checks<2 THEN '等待再次只读核查' ELSE ?5 END,
                revision=revision+1 WHERE account=?1 AND job=?2 AND id=?3",
                params![account,work.job,work.id,crate::store::now(),detail])?;
            return Ok(());
        }
        tx.execute("UPDATE items SET state=?4,detail=?5,actual=?6,revision=revision+1 WHERE account=?1 AND job=?2 AND id=?3",
            params![account, work.job, work.id, state, detail, actual])?;
        if state == "done" {
            tx.execute("UPDATE items SET tracking=0,detail='已处理同步冲突',revision=revision+1
                WHERE account=?1 AND id=(SELECT conflict_item FROM jobs WHERE account=?1 AND id=?2)",
                params![account,work.job])?;
        }
        if let (Some(rule), Some(baseline)) = (&work.rule, baseline) {
            crate::sync::save_baseline(tx, account, rule, baseline)?;
        }
        Ok(())
    });
}

async fn execute(
    queue: &Queue,
    account: &str,
    drive: PersonalDrive<'_>,
    work: &Work,
) -> Result<Option<String>> {
    use crate::protocol::Decision;
    let step = &work.step;
    writable(queue, account, work)?;
    if step.relative.is_some() {
        crate::sync::check_roots(&queue.guard, drive, step).await?;
        step.confirm_file().await?;
    } else if let Some(root) = &step.root_local {
        ensure!(
            queue.guard.check(root, false)? == *root
                && Some(crate::sync::local_identity(root)?) == step.root_local_id,
            "本地目标根身份已变化"
        );
    }
    if step.verified {
        return Ok(Some(step.target.clone()));
    }
    let shared = if step.shared {
        Some(super::share::resolve(queue, account, drive, work).await?)
    } else {
        None
    };
    if !step.shared
        && matches!(
            step.op,
            Operation::Download
                | Operation::Copy
                | Operation::Move
                | Operation::Rename
                | Operation::Remove
        )
    {
        let source = plan::resolve(drive, &step.source).await?;
        ensure!(source == step.source, "云端源已变化，请重新预览");
    }
    if step.op == Operation::SaveShare {
        let (link, source) = shared.context("分享授权已失效")?;
        return super::share::save(queue, account, drive, work, &link, &source).await;
    }
    if let Some(expected) = &step.destination_id {
        let parent = plan::parent(&step.target);
        let actual = plan::metadata(drive, parent)
            .await?
            .context("目标父目录已消失")?;
        ensure!(
            &actual.id == expected && actual.is_folder(),
            "目标父目录已变化"
        );
    } else if let Some(parent) = step.parent {
        let expected = queue.store.read(|conn| {
            Ok(conn.query_row("SELECT actual FROM items WHERE account=?1 AND job=?2 AND ordinal=?3 AND state='done'",
                params![account, work.job, parent], |row| row.get::<_,Option<String>>(0)).optional()?.flatten())
        })?;
        if !matches!(step.op, Operation::Download) {
            let expected = expected.context("缺少云端父目录证据")?;
            let actual = plan::metadata(drive, plan::parent(&step.target))
                .await?
                .context("父目录已失效")?;
            ensure!(expected == actual.id, "父目录已被替换");
        }
    }
    let policy = if step.decision == Decision::KeepBoth {
        ConflictPolicy::AllowFileConflict
    } else {
        ConflictPolicy::Reject
    };
    let source_ref = EntryRef::Located {
        path: &step.source.path,
        id: &step.source.id,
    };
    let actual = match step.op {
        Operation::Upload => {
            let local = queue
                .guard
                .check(Path::new(&step.source.path), step.source.dir)?;
            ensure!(
                local == Path::new(&step.source.path),
                "上传来源路径身份已变化"
            );
            if step.source.dir {
                ensure!(local.is_dir(), "上传源目录已变化");
                let id = if let Some(existing) = plan::metadata(drive, &step.target).await? {
                    ensure!(
                        existing.is_folder() && step.existing_id.as_ref() == Some(&existing.id),
                        "上传目标目录已变化"
                    );
                    existing.id
                } else {
                    drive.mkdir(&step.target).await?;
                    plan::metadata(drive, &step.target)
                        .await?
                        .context("尚未查到已创建目录")?
                        .id
                };
                Some(id)
            } else {
                ensure!(local.is_file(), "上传源文件已变化");
                if step.decision == Decision::Overwrite {
                    let version = RemoteFileVersion::new(
                        step.existing_id.as_deref().context("缺少云端旧版本身份")?,
                        step.existing_hash
                            .as_deref()
                            .context("缺少云端旧版本摘要")?,
                    )?;
                    let options = UploadOptions::default()
                        .with_conflict(UploadConflict::ReplaceIfUnchanged(version));
                    Some(
                        drive
                            .upload_with_options(local, &step.target, options)
                            .await?,
                    )
                } else {
                    if let Some(existing) = plan::metadata(drive, &step.target).await? {
                        ensure!(
                            policy == ConflictPolicy::AllowFileConflict && existing.is_file(),
                            "上传目标已存在"
                        );
                    }
                    let options = UploadOptions::default()
                        .with_conflict(policy)
                        .with_version_cache(queue.versions.clone());
                    Some(
                        drive
                            .upload_with_options(local, &step.target, options)
                            .await?,
                    )
                }
            }
        }
        Operation::SaveShare => unreachable!(),
        Operation::Download => {
            let local = queue
                .guard
                .check(Path::new(&step.target), step.source.dir)?;
            ensure!(local == Path::new(&step.target), "下载目标路径身份已变化");
            if step.source.dir {
                if !local.is_dir() {
                    // 目录创建为单独子项，后续文件只有在此项成功后才可派发。
                    record(
                        queue,
                        account,
                        work,
                        Event::Intent(Effect::Publish {
                            path: local.clone(),
                            temporary: local.clone(),
                            sha256: String::new(),
                        }),
                    )?;
                    std::fs::create_dir(&local)?;
                    let id = crate::sync::local_identity(&local)?;
                    record(queue, account, work, Event::Receipt(Receipt::Object(id)))?;
                }
            } else {
                let version;
                let conflict = if step.decision == Decision::Overwrite {
                    version = FileVersion::from_parts(
                        step.existing_id
                            .as_deref()
                            .context("缺少确认时的目标文件身份")?,
                        step.existing_hash
                            .as_deref()
                            .context("缺少确认时的目标文件摘要")?,
                    )?;
                    DownloadConflict::ReplaceIfUnchanged(&version)
                } else {
                    ensure!(!local.try_exists()?, "下载目标已存在");
                    DownloadConflict::Reject
                };
                if let Some((_, entry)) = shared {
                    drive.download_shared_file(&entry, &local, conflict).await?;
                } else {
                    let options = DownloadOptions::default()
                        .with_exact_path(&local)
                        .with_conflict(conflict);
                    drive.download_with_options(source_ref, options).await?;
                }
            }
            Some(local.to_str().context("本地路径不可表示")?.into())
        }
        Operation::Mkdir => {
            drive.mkdir(&step.target).await?;
            Some(step.target.clone())
        }
        Operation::Rename => {
            // 按已核实的路径查找同级冲突，写入意图仍须匹配所选 ID，避免从根目录反查。
            let result = drive
                .rename_with_options(source_ref, plan::leaf(&step.target), policy)
                .await?;
            Some(result.entry.path.context("重命名回执缺少实际路径")?)
        }
        Operation::Copy => {
            super::location::before_copy(queue, account, drive, work).await?;
            drive
                .cp_with_options(&[source_ref], plan::parent(&step.target), policy)
                .await?;
            Some(super::location::copied(queue, account, drive, work).await?)
        }
        Operation::Move => {
            drive
                .mv_with_options(&[source_ref], plan::parent(&step.target), policy)
                .await?;
            Some(super::location::relocated(drive, step).await?)
        }
        Operation::Remove => {
            drive
                .prepare_remove(
                    source_ref,
                    RemoveOptions::default().with_recursive(step.source.dir),
                )
                .await?
                .execute()
                .await?;
            None
        }
        Operation::Restore => {
            let entries = plan::trash_entries(drive, std::slice::from_ref(&step.source)).await?;
            ensure!(
                entries
                    .get(&step.source.id)
                    .is_some_and(|current| current.dir == step.source.dir),
                "回收站条目已变化"
            );
            drive
                .restore_from_trash(std::slice::from_ref(&step.source.id))
                .await?;
            super::location::restored(queue, account, drive, step).await
        }
        Operation::Purge => {
            let entries = plan::trash_entries(drive, std::slice::from_ref(&step.source)).await?;
            ensure!(
                entries
                    .get(&step.source.id)
                    .is_some_and(|current| current.dir == step.source.dir),
                "回收站条目已变化"
            );
            drive
                .purge_from_trash(std::slice::from_ref(&step.source.id))
                .await?;
            None
        }
        Operation::Sync(_) => bail!("同步项缺少执行动作"),
    };
    Ok(actual)
}
