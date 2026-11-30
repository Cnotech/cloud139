use crate::cli::RenameArgs;
use crate::presentation::operation::OperationResult;
use cloud139::Cloud139;

pub(super) async fn execute(args: RenameArgs, cloud: &Cloud139) -> anyhow::Result<OperationResult> {
    cloud.rename(&args.source, &args.target, args.force).await?;
    Ok(OperationResult::Renamed { name: args.target })
}
