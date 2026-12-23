use crate::cli::MvArgs;
use crate::presentation::mv::MvOutput;
use cloud139::{ConflictOptions, PersonalDrive};

pub(super) async fn execute(args: MvArgs, cloud: PersonalDrive<'_>) -> anyhow::Result<MvOutput> {
    let mut options = ConflictOptions::default();
    options.allow_file_conflict = args.force;
    cloud
        .move_entries_with_options(&args.source, &args.target, options)
        .await?;
    Ok(MvOutput {
        target: args.target,
        sources: args.source,
    })
}
