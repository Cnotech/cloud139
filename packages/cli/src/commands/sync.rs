use crate::cli::{OutputFormat, SyncArgs};
use crate::error::CommandExit;
use crate::presentation::sync::SyncOutput;
use crate::presentation::transfer::Transfers;
use cloud139::sync::{SyncEndpoint, SyncOptions, SyncPlanOptions, SyncRequest};
use cloud139::{ClientError, PersonalDrive};

fn parse_endpoint(value: &str) -> SyncEndpoint {
    match value.strip_prefix("cloud:") {
        Some(path) => SyncEndpoint::Cloud(path.trim().to_owned()),
        None => SyncEndpoint::Local(value.into()),
    }
}

fn preflight_error(error: ClientError) -> CommandExit {
    let message = match &error {
        ClientError::InvalidSyncEndpoints {
            both_remote: false, ..
        } => "SRC 和 DEST 都是本地路径，请使用 cp/mv 或系统工具",
        ClientError::InvalidSyncEndpoints {
            both_remote: true, ..
        } => "SRC 和 DEST 都是云端路径，请使用 cp/mv 命令",
        ClientError::VerifyRequiresUpload => "--verify 要求目标路径以 cloud: 开头",
        ClientError::VerifyRequiresSerial => "--verify 只允许 -j 1",
        _ => return CommandExit::invalid_arguments(error),
    };
    CommandExit::invalid_arguments_with_message(error, message)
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
    .map_err(preflight_error)
}

// 只有扫描本地源后才能判断这两项参数限制。其余扫描失败仍按操作错误报告。
fn scan_error(error: ClientError) -> anyhow::Error {
    let message = match &error {
        ClientError::VerifyDeleteRequiresSourceFile => {
            "--verify --delete 要求同步范围内至少有一个源文件"
        }
        ClientError::DeleteRequiresDirectory => "单文件同步不支持 --delete",
        _ => return error.into(),
    };
    CommandExit::invalid_arguments_with_message(error, message).into()
}

pub(super) async fn execute(
    args: SyncArgs,
    request: SyncRequest,
    cloud: PersonalDrive<'_>,
    format: OutputFormat,
    transfers: &Transfers,
) -> anyhow::Result<SyncOutput> {
    crate::debug!("开始同步扫描 event=sync_phase_start phase=scan");
    let mut options = SyncPlanOptions::default();
    options.track_paths = format != OutputFormat::Text;
    let plan = cloud.plan_sync_with_options(request, options).await;
    crate::debug!(
        "结束同步扫描 event=sync_phase_end phase=scan ok={}",
        plan.is_ok()
    );
    let plan = plan.map_err(scan_error)?;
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
        return Ok(SyncOutput::preview(
            args.src,
            args.dest,
            plan,
            args.verify,
            blocked,
        ));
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
    Ok(SyncOutput::outcome(args.src, args.dest, outcome, failure))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_errors_preserve_the_cause_and_only_reclassify_argument_errors() {
        let error = scan_error(ClientError::DeleteRequiresDirectory);
        assert_eq!(error.downcast_ref::<CommandExit>().unwrap().code(), 2);
        assert_eq!(error.to_string(), "单文件同步不支持 --delete");
        assert!(matches!(
            error.root_cause().downcast_ref::<ClientError>(),
            Some(ClientError::DeleteRequiresDirectory)
        ));

        let error = scan_error(ClientError::FileNotFound);
        assert!(error.downcast_ref::<CommandExit>().is_none());
        assert!(matches!(
            error.downcast_ref::<ClientError>(),
            Some(ClientError::FileNotFound)
        ));
    }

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
