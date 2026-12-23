use crate::cli::RenameArgs;
use crate::presentation::operation::OperationResult;
use cloud139::{ConflictOptions, PersonalDrive};

pub(super) async fn execute(
    args: RenameArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<OperationResult> {
    let mut options = ConflictOptions::default();
    options.allow_file_conflict = args.force;
    let changed = cloud
        .rename_if_changed(&args.source, &args.target, options)
        .await?;
    if !changed {
        return Ok(OperationResult::Unchanged {
            name: args.target,
            source: args.source,
        });
    }
    Ok(OperationResult::Renamed {
        name: args.target,
        source: args.source,
    })
}
