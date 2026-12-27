use crate::cli::{OutputFormat, SyncArgs};
use crate::error::CommandExit;
use crate::presentation::output::sync::SyncOutput;
use crate::presentation::progress::transfer::Transfers;
use cloud139::sync::{SyncEndpoint, SyncOptions, SyncPlan, SyncPlanOptions, SyncRequest};
use cloud139::{ClientError, PersonalDrive};

fn parse_endpoint(value: &str) -> SyncEndpoint {
    match value.strip_prefix("cloud:") {
        Some(path) => SyncEndpoint::Cloud(path.trim().to_owned()),
        None => SyncEndpoint::Local(value.into()),
    }
}

fn preflight_error(error: ClientError) -> CommandExit {
    let message = match &error {
        ClientError {
            detail:
                cloud139::ClientErrorDetail::InvalidSyncEndpoints {
                    both_remote: false, ..
                },
            ..
        } => "SRC 和 DEST 都是本地路径，请使用 cp/mv 或系统工具",
        ClientError {
            detail:
                cloud139::ClientErrorDetail::InvalidSyncEndpoints {
                    both_remote: true, ..
                },
            ..
        } => "SRC 和 DEST 都是云端路径，请使用 cp/mv 命令",
        ClientError {
            detail: cloud139::ClientErrorDetail::VerifyRequiresUpload,
            ..
        } => "--verify 要求目标路径以 cloud: 开头",
        ClientError {
            detail: cloud139::ClientErrorDetail::VerifyRequiresSerial,
            ..
        } => "--verify 只允许 -j 1",
        _ => return CommandExit::invalid_arguments(error),
    };
    CommandExit::invalid_arguments_with_message(error, message)
}

pub(super) fn preflight(args: &SyncArgs) -> Result<SyncRequest, CommandExit> {
    let options = SyncOptions::default()
        .with_recursive(args.recursive)
        .with_exclude(args.exclude.clone())
        .with_dry_run(args.dry_run)
        .with_jobs(args.jobs)
        .with_delete(args.delete)
        .with_replace_directories(args.replace_directories)
        .with_verify(args.verify);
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
        ClientError {
            detail: cloud139::ClientErrorDetail::VerifyDeleteRequiresSourceFile,
            ..
        } => "--verify --delete 要求同步范围内至少有一个源文件",
        ClientError {
            detail: cloud139::ClientErrorDetail::DeleteRequiresDirectory,
            ..
        } => "单文件同步不支持 --delete",
        _ => return error.into(),
    };
    CommandExit::invalid_arguments_with_message(error, message).into()
}

async fn scan(
    request: SyncRequest,
    cloud: PersonalDrive<'_>,
    format: OutputFormat,
) -> anyhow::Result<SyncPlan> {
    crate::debug!("开始同步扫描 event=sync_phase_start phase=scan");
    let options = match format {
        OutputFormat::Text => SyncPlanOptions::default(),
        _ => SyncPlanOptions::default().with_path_details(true),
    };
    let plan = cloud.plan_sync_with_options(request, options).await;
    crate::debug!(
        "结束同步扫描 event=sync_phase_end phase=scan ok={}",
        plan.is_ok()
    );
    plan.map_err(scan_error)
}

pub(super) async fn execute(
    args: SyncArgs,
    request: SyncRequest,
    cloud: PersonalDrive<'_>,
    format: OutputFormat,
    transfers: &Transfers,
) -> anyhow::Result<SyncOutput> {
    let plan = scan(request, cloud, format).await?;

    crate::debug!("开始同步执行 event=sync_phase_start phase=execute");
    if plan.is_dry_run() {
        crate::debug!(
            "结束同步执行 event=sync_phase_end phase=execute ok={}",
            !plan.has_conflicts()
        );
        return Ok(SyncOutput::preview(args.src, args.dest, plan));
    }

    transfers.prepare_sync(&plan);
    let outcome = transfers.with_display(plan.execute()).await;
    crate::debug!(
        "结束同步执行 event=sync_phase_end phase=execute ok={}",
        outcome.as_ref().is_ok_and(|result| result.is_success())
    );
    Ok(SyncOutput::outcome(args.src, args.dest, outcome?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_errors_preserve_the_cause_and_only_reclassify_argument_errors() {
        let error = scan_error(ClientError::new(
            cloud139::ClientErrorDetail::DeleteRequiresDirectory,
        ));
        assert_eq!(error.downcast_ref::<CommandExit>().unwrap().code(), 2);
        assert_eq!(error.to_string(), "单文件同步不支持 --delete");
        assert!(matches!(
            error.root_cause().downcast_ref::<ClientError>(),
            Some(ClientError {
                detail: cloud139::ClientErrorDetail::DeleteRequiresDirectory,
                ..
            })
        ));

        let error = scan_error(ClientError::new(cloud139::ClientErrorDetail::FileNotFound));
        assert!(error.downcast_ref::<CommandExit>().is_none());
        assert!(matches!(
            error.downcast_ref::<ClientError>(),
            Some(ClientError {
                detail: cloud139::ClientErrorDetail::FileNotFound,
                ..
            })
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
