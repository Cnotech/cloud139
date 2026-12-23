use crate::cli::MvArgs;
use crate::presentation::operation::OperationResult;
use cloud139::{ConflictOptions, PersonalDrive};

pub(super) async fn execute(
    args: MvArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<OperationResult> {
    let mut options = ConflictOptions::default();
    options.allow_file_conflict = args.force;
    cloud
        .move_entries_with_options(&args.source, &args.target, options)
        .await?;
    Ok(OperationResult::Accepted {
        target: args.target,
        sources: args.source,
    })
}
