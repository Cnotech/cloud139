use crate::cli::RenameArgs;
use crate::error::CommandContext;
use crate::presentation::output::rename::RenameOutput;
use anyhow::Context;
use cloud139::{ClientError, PersonalDrive};

pub(super) async fn execute(
    args: RenameArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<RenameOutput> {
    let policy = super::conflict_policy(args.force);
    let result = cloud
        .rename_with_options(&args.source, &args.target, policy)
        .await
        .with_context(|| {
            CommandContext::new(format!("远程源路径 {}", args.source)).with_hint(hint)
        })?;
    Ok(RenameOutput::new(
        args.source,
        result.entry.name,
        result.changed,
    ))
}

fn hint(error: &ClientError) -> Option<&'static str> {
    match error.detail() {
        cloud139::ClientErrorDetail::DirectoryConflict { .. } => {
            Some("涉及目录的同名冲突不能强制处理，请使用其他名称")
        }
        _ => None,
    }
}
