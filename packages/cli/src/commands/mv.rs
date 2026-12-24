use crate::cli::MvArgs;
use crate::error::CommandContext;
use crate::presentation::output::mv::MvOutput;
use anyhow::Context;
use cloud139::PersonalDrive;

pub(super) async fn execute(args: MvArgs, cloud: PersonalDrive<'_>) -> anyhow::Result<MvOutput> {
    let policy = super::conflict_policy(args.force);
    let sources: Vec<_> = args.source.iter().map(cloud139::EntryRef::from).collect();
    cloud
        .mv_with_options(&sources, &args.target, policy)
        .await
        .with_context(|| {
            CommandContext::new(format!("{} → {}", args.source.join("、"), args.target))
        })?;
    Ok(MvOutput {
        target: args.target,
        sources: args.source,
    })
}
