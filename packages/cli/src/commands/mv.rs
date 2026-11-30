use crate::cli::MvArgs;
use crate::presentation::operation::OperationResult;
use cloud139::Cloud139;

pub(super) async fn execute(args: MvArgs, cloud: &Cloud139) -> anyhow::Result<OperationResult> {
    cloud
        .move_entries(&args.source, &args.target, args.force)
        .await?;
    Ok(OperationResult::Accepted {
        target: args.target,
    })
}
