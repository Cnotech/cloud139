use crate::cli::CpArgs;
use crate::presentation::operation::OperationResult;
use cloud139::{Cloud139, ConflictOptions};

pub(super) async fn execute(args: CpArgs, cloud: &Cloud139) -> anyhow::Result<OperationResult> {
    let mut options = ConflictOptions::default();
    options.allow_file_conflict = args.force;
    cloud
        .copy_with_options(&args.source, &args.target, options)
        .await?;
    Ok(OperationResult::Accepted {
        target: args.target,
    })
}
