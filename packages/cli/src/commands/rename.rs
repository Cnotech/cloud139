use crate::cli::RenameArgs;
use crate::presentation::rename::RenameOutput;
use cloud139::{ConflictOptions, PersonalDrive};

pub(super) async fn execute(
    args: RenameArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<RenameOutput> {
    let mut options = ConflictOptions::default();
    options.allow_file_conflict = args.force;
    let changed = cloud
        .rename_if_changed(&args.source, &args.target, options)
        .await?;
    Ok(RenameOutput::new(args.source, args.target, changed))
}
