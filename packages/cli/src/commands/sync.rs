use crate::cli::{OutputFormat, SyncArgs};
use crate::error::{CommandExit, client_error_message};
use crate::presentation::CommandResult;
use crate::presentation::transfer::Transfers;
use cloud139::sync::{SyncEndpoint, SyncOptions, SyncPlanOptions, SyncRequest};
use cloud139::{ClientError, PersonalDrive};

fn parse_endpoint(value: &str) -> SyncEndpoint {
    match value.strip_prefix("cloud:") {
        Some(path) => SyncEndpoint::Cloud(path.trim().to_owned()),
        None => SyncEndpoint::Local(value.into()),
    }
}

pub(super) fn preflight(args: &SyncArgs) -> Result<SyncRequest, CommandExit> {
    let mut options = SyncOptions::default();
    options.recursive = args.recursive;
    options.exclude = args.exclude.clone();
    options.dry_run = args.dry_run;
    options.jobs = args.jobs;
    options.delete = args.delete;
    options.verify = args.verify;
    SyncRequest::new(
        parse_endpoint(&args.src),
        parse_endpoint(&args.dest),
        options,
    )
    .map_err(|error| CommandExit::new(2, client_error_message(&error)))
}

pub(super) async fn execute(
    args: SyncArgs,
    request: SyncRequest,
    cloud: PersonalDrive<'_>,
    format: OutputFormat,
    transfers: &Transfers,
) -> anyhow::Result<CommandResult> {
    crate::debug!("开始同步扫描 event=sync_phase_start phase=scan");
    let mut options = SyncPlanOptions::default();
    options.track_paths = format != OutputFormat::Text;
    let plan = cloud.plan_sync_with_options(request, options).await;
    crate::debug!(
        "结束同步扫描 event=sync_phase_end phase=scan ok={}",
        plan.is_ok()
    );
    // 这两项参数限制只有扫描本地源后才能判断。其余扫描错误保留原始错误链。
    let plan = match plan {
        Err(
            error @ (ClientError::VerifyDeleteRequiresSourceFile
            | ClientError::DeleteRequiresDirectory),
        ) => {
            return Err(CommandExit::new(2, client_error_message(&error)).into());
        }
        other => other?,
    };
    if format == OutputFormat::Text && !args.dry_run && !args.verify {
        let mut sizes = plan.actions().iter().filter_map(|action| action.size());
        let files = sizes.clone().count();
        if files > 1 {
            transfers.set_batch(files, sizes.try_fold(0u64, u64::checked_add));
        }
    }
    crate::debug!("开始同步执行 event=sync_phase_start phase=execute");
    // 文本预览直接交付原计划，避免复制所有路径。结构化预览仍需执行计划生成报告。
    if format == OutputFormat::Text && args.dry_run {
        let blocked = plan.actions().iter().any(|action| action.is_conflict());
        crate::debug!(
            "结束同步执行 event=sync_phase_end phase=execute ok={}",
            !blocked
        );
        return Ok(CommandResult::SyncPreview {
            plan: Box::new(plan),
            source: args.src,
            destination: args.dest,
            verify: args.verify,
            blocked,
        });
    }
    let outcome = transfers.with_display(plan.execute()).await;
    crate::debug!(
        "结束同步执行 event=sync_phase_end phase=execute ok={}",
        outcome.as_ref().is_ok_and(|result| result.failed() == 0)
    );
    let outcome = outcome?;
    let failed = outcome.failed();
    let failure = (!args.dry_run && failed > 0)
        .then(|| CommandExit::new(1, format!("同步未完成: {failed} 个失败")));
    Ok(CommandResult::Sync {
        outcome: Box::new(outcome),
        source: args.src,
        destination: args.dest,
        failure,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sync_endpoints() {
        for path in ["/remote/docs", "remote/docs/", "", "/"] {
            assert_eq!(
                parse_endpoint(&format!("cloud:{path}")),
                SyncEndpoint::Cloud(path.into())
            );
        }
        assert_eq!(
            parse_endpoint("./local/docs"),
            SyncEndpoint::Local("./local/docs".into())
        );
    }
}
