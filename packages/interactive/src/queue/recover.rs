use super::journal::{BatchItem, Event, Receipt, Step as Effect};
use anyhow::{Context, Result, ensure};
use cloud139::PersonalDrive;

use super::{
    Queue, Work, plan,
    record::{evidence, record},
};

pub(super) enum Recovery {
    Done(Option<String>),
    Failed,
    Unknown,
}

pub(super) async fn recover(
    queue: &Queue,
    account: &str,
    drive: PersonalDrive<'_>,
    work: &Work,
) -> Result<Recovery> {
    let evidence = evidence(queue, account, work)?;
    let Some((effect, receipts)) = evidence.last() else {
        return Ok(Recovery::Unknown);
    };
    let step = &work.step;
    let replacing_cloud = matches!(step.op, crate::protocol::Operation::Upload)
        && step.decision == crate::protocol::Decision::Overwrite;
    if replacing_cloud && !matches!(effect, Effect::Batch { .. }) {
        return Ok(Recovery::Unknown);
    }
    match effect {
        Effect::SaveShare => {
            ensure!(
                step.shared && step.op == crate::protocol::Operation::SaveShare,
                "转存记录与任务不符"
            );
            if let [Receipt::Batch(task)] = receipts.as_slice() {
                return super::share::verify(drive, step, task).await;
            }
            return Ok(Recovery::Unknown);
        }
        Effect::Batch {
            sources, operation, ..
        } => {
            ensure!(operation.matches(step), "批量回执与原任务类型不符");
            let Some(index) = sources.iter().position(|id| {
                id == if replacing_cloud {
                    step.existing_id.as_deref().unwrap_or_default()
                } else {
                    &step.source.id
                }
            }) else {
                return Ok(Recovery::Unknown);
            };
            let recorded = receipts.iter().rev().find_map(|receipt| match receipt {
                Receipt::BatchResults(results) => Some(results.clone()),
                _ => None,
            });
            let results = if let Some(results) = recorded.filter(|results| {
                results
                    .get(index)
                    .is_some_and(|item| *item != BatchItem::Unknown)
            }) {
                results
            } else if let Some(task) = receipts.iter().find_map(|receipt| match receipt {
                Receipt::Batch(task) => Some(task),
                _ => None,
            }) {
                let task = cloud139::execution::BatchTask::new(task, sources, (*operation).into())?;
                let results: Vec<BatchItem> = drive
                    .wait_batch(&task)
                    .await?
                    .into_iter()
                    .map(|row| row.status.into())
                    .collect();
                record(
                    queue,
                    account,
                    work,
                    Event::Receipt(Receipt::BatchResults(results.clone())),
                )?;
                results
            } else {
                match step.op {
                    crate::protocol::Operation::Move => {
                        return Ok(Recovery::Done(Some(
                            super::location::relocated(drive, step).await?,
                        )));
                    }
                    crate::protocol::Operation::Remove
                        if !plan::trash_entries(drive, std::slice::from_ref(&step.source))
                            .await?
                            .is_empty() =>
                    {
                        return Ok(Recovery::Done(None));
                    }
                    _ => return Ok(Recovery::Unknown),
                }
            };
            if !replacing_cloud && results.get(index) == Some(&BatchItem::Failed) {
                return Ok(Recovery::Failed);
            }
            if results.get(index) == Some(&BatchItem::Done) {
                if replacing_cloud {
                    let id = evidence.iter().find_map(|(_, receipts)| {
                        receipts.iter().find_map(|receipt| match receipt {
                            Receipt::Upload { id, .. } => Some(id),
                            _ => None,
                        })
                    });
                    let current = plan::metadata(drive, &step.target).await?;
                    if !current
                        .as_ref()
                        .is_some_and(|entry| Some(&entry.id) == id && plan::sha(entry) == step.hash)
                    {
                        return Ok(Recovery::Unknown);
                    }
                }
                let actual = match step.op {
                    crate::protocol::Operation::Copy => {
                        Some(super::location::copied(queue, account, drive, work).await?)
                    }
                    crate::protocol::Operation::Move => {
                        Some(super::location::relocated(drive, step).await?)
                    }
                    crate::protocol::Operation::Restore => {
                        super::location::restored(queue, account, drive, step).await
                    }
                    crate::protocol::Operation::Remove | crate::protocol::Operation::Purge => None,
                    _ => Some(step.target.clone()),
                };
                return Ok(Recovery::Done(actual));
            }
        }
        Effect::Upload {
            sha256,
            parent,
            size,
            ..
        }
        | Effect::CompleteUpload {
            sha256,
            parent,
            size,
            ..
        } => {
            let id = match effect {
                Effect::CompleteUpload { id, .. } => Some(id),
                _ => receipts.iter().find_map(|receipt| match receipt {
                    Receipt::Upload { id, .. } => Some(id),
                    _ => None,
                }),
            };
            if let Some(id) = id {
                let directory = plan::parent(&step.target);
                let target = plan::metadata(drive, directory)
                    .await?
                    .context("上传父目录不可用")?;
                ensure!(&target.id == parent, "上传父目录身份已变化");
                let items = plan::list(drive, directory).await?;
                if let Some(entry) = items.iter().find(|entry| {
                    &entry.id == id
                        && entry.size == Some(*size)
                        && plan::sha(entry).as_ref() == Some(sha256)
                }) {
                    return Ok(Recovery::Done(Some(plan::join(directory, &entry.name))));
                }
            }
        }
        Effect::Publish {
            path,
            temporary,
            sha256,
        } => {
            let path = queue.guard.check(path, false)?;
            let confirmed = if sha256.is_empty() {
                let id = crate::sync::local_identity(&path).ok();
                id.is_some_and(|id| {
                    receipts.iter().any(
                        |receipt| matches!(receipt, Receipt::Object(expected) if *expected == id),
                    )
                })
            } else {
                !temporary.try_exists()?
                    && path.is_file()
                    && &hex::encode(cloud139::download::FileVersion::read(&path).await?.sha256())
                        == sha256
            };
            if confirmed {
                return Ok(Recovery::Done(Some(step.target.clone())));
            }
        }
        Effect::Rename { id, .. } if id == &step.source.id => {
            return Ok(Recovery::Done(Some(
                super::location::relocated(drive, step).await?,
            )));
        }
        Effect::Rename { .. } => return Ok(Recovery::Unknown),
        Effect::Mkdir { .. } => {
            if let Some(entry) = plan::metadata(drive, &step.target)
                .await?
                .filter(cloud139::Entry::is_folder)
                && receipts
                    .iter()
                    .any(|receipt| matches!(receipt, Receipt::Object(id) if *id == entry.id))
            {
                return Ok(Recovery::Done(Some(
                    if step.source.dir && matches!(step.op, crate::protocol::Operation::Upload) {
                        entry.id
                    } else {
                        step.target.clone()
                    },
                )));
            }
        }
    }
    Ok(Recovery::Unknown)
}
