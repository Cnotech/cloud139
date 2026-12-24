use crate::cli::MvArgs;
use crate::error::CommandContext;
use crate::presentation::output::mv::MvOutput;
use anyhow::Context;
use cloud139::{ConflictOptions, PersonalDrive};

pub(super) async fn execute(args: MvArgs, cloud: PersonalDrive<'_>) -> anyhow::Result<MvOutput> {
    let mut options = ConflictOptions::default();
    options.allow_file_conflict = args.force;
    let sources: Vec<_> = args.source.iter().map(cloud139::EntryRef::from).collect();
    cloud
        .move_entries_with_options(&sources, &args.target, options)
        .await
        .with_context(|| {
            CommandContext::new(format!("{} → {}", args.source.join("、"), args.target))
        })?;
    Ok(MvOutput {
        target: args.target,
        sources: args.source,
    })
}
