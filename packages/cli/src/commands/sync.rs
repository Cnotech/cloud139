use crate::cli::{OutputFormat, SyncArgs};
use crate::error::{CommandExit, client_error_message};
use crate::presentation::console::Console;
use crate::presentation::sync::{print_outcome, print_plan};
use cloud139::Cloud139;
use cloud139::sync::{SyncOptions, SyncPlanOptions, SyncRequest};

pub(super) fn preflight(
    args: &SyncArgs,
    format: OutputFormat,
    show_terminal: bool,
) -> Result<SyncRequest, CommandExit> {
    let mut options = SyncOptions::default();
    options.recursive = args.recursive;
    options.exclude = args.exclude.clone();
    options.dry_run = args.dry_run;
    options.jobs = args.jobs;
    options.print_actions = format != OutputFormat::Ndjson && !show_terminal && !args.dry_run;
    options.delete = args.delete;
    options.verify = args.verify;
    SyncRequest::from_paths(&args.src, &args.dest, options)
        .map_err(|error| CommandExit::new(2, client_error_message(&error)))
}

pub(super) async fn execute(
    args: SyncArgs,
    request: SyncRequest,
    cloud: &Cloud139,
    console: Console,
) -> anyhow::Result<()> {
    crate::debug!("开始同步扫描 event=sync_phase_start phase=scan");
    let mut options = SyncPlanOptions::default();
    options.track_paths = console.format != OutputFormat::Text;
    let plan = cloud.plan_sync_with_options(request, options).await;
    crate::debug!(
        "结束同步扫描 event=sync_phase_end phase=scan ok={}",
        plan.is_ok()
    );
    let plan = plan.map_err(|error| CommandExit::new(2, client_error_message(&error)))?;
    if args.dry_run && console.format != OutputFormat::Ndjson {
        print_plan(plan.actions());
    }
    crate::debug!("开始同步执行 event=sync_phase_start phase=execute");
    let outcome = plan.execute().await;
    crate::debug!(
        "结束同步执行 event=sync_phase_end phase=execute ok={}",
        outcome.as_ref().is_ok_and(|result| result.failed() == 0)
    );
    let outcome = outcome?;
    let failed = outcome.failed();
    print_outcome(outcome, &args.src, &args.dest, args.dry_run, console)?;
    if !args.dry_run && failed > 0 {
        return Err(CommandExit::new(1, format!("同步未完成: {failed} 个失败")).into());
    }
    Ok(())
}
