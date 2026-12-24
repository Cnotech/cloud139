use anyhow::{Context, Result, ensure};
use cloud139::PersonalDrive;
use rusqlite::{Transaction, params};
use std::path::Path;

use crate::{
    paths::Guard,
    protocol::{Decision, Operation},
    queue::{Step, plan},
    store::now,
};

pub(crate) struct Baseline {
    path: String,
    digest: String,
    destination: String,
}

pub(crate) async fn confirmation(
    guard: &Guard,
    drive: PersonalDrive<'_>,
    step: &Step,
    actual: &Option<String>,
) -> Result<Option<Baseline>> {
    if step.source.dir
        || step.decision == Decision::KeepBoth
        || (step.decision == Decision::Skip && !step.verified)
        || matches!(step.decision, Decision::Rename(_))
    {
        return Ok(None);
    }
    let Some(path) = step.relative.clone() else {
        return Ok(None);
    };
    if actual.as_ref() != Some(&step.target) {
        return Ok(None);
    }
    let upload = matches!(step.op, Operation::Upload);
    let local = guard.check(
        Path::new(if upload {
            &step.source.path
        } else {
            &step.target
        }),
        false,
    )?;
    let (digest, identity) = tokio::task::spawn_blocking(move || {
        let identity = plan::local_version(&local.symlink_metadata()?)?;
        let digest = plan::digest(&local)?;
        ensure!(
            identity == plan::local_version(&local.symlink_metadata()?)?,
            "本地同步文件在校验期间变化"
        );
        Ok::<_, anyhow::Error>((digest, identity))
    })
    .await??;
    let remote = if upload {
        &step.target
    } else {
        &step.source.path
    };
    let remote = plan::metadata(drive, remote)
        .await?
        .context("云端同步条目尚未可见")?;
    if plan::sha(&remote).as_ref() != Some(&digest)
        || step
            .hash
            .as_ref()
            .is_some_and(|expected| expected != &digest)
        || (!upload && remote.id != step.source.id)
    {
        return Ok(None);
    }
    let destination = if upload { remote.id } else { identity };
    Ok(Some(Baseline {
        path,
        digest,
        destination,
    }))
}

pub(crate) fn save_baseline(
    tx: &Transaction<'_>,
    account: &str,
    rule: &str,
    baseline: Baseline,
) -> Result<()> {
    tx.execute("INSERT INTO baselines(account,rule,version,path,source,destination,confirmed)
        SELECT account,id,version,?3,?4,?5,?6 FROM rules WHERE account=?1 AND id=?2
        ON CONFLICT(account,rule,version,path) DO UPDATE SET source=excluded.source,destination=excluded.destination,confirmed=excluded.confirmed",
        params![account,rule,baseline.path,baseline.digest,baseline.destination,now()])?;
    Ok(())
}
