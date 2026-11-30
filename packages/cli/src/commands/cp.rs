use crate::cli::CpArgs;
use crate::presentation::operation::OperationResult;
use cloud139::Cloud139;

pub(super) async fn execute(args: CpArgs, cloud: &Cloud139) -> anyhow::Result<OperationResult> {
    cloud.copy(&args.source, &args.target, args.force).await?;
    Ok(OperationResult::Accepted {
        target: args.target,
    })
}
