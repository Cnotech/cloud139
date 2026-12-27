use crate::cli::{DeleteArgs, OutputFormat};
use crate::debug;
use crate::error::CommandContext;
use crate::presentation::output::delete::DeleteOutput;
use crate::presentation::prompt::delete::confirm;
use anyhow::Context;
use cloud139::{ClientError, EntryRef, PersonalDrive, remove::RemoveOptions};

fn context(args: &DeleteArgs) -> CommandContext {
    CommandContext::new(format!("远程路径 {}", args.path)).with_hint(|error| match error {
        ClientError {
            detail: cloud139::ClientErrorDetail::RecursiveRemoveRequired,
            ..
        } => Some("删除目录需要显式指定 -r / --recursive，目录及其内容将移入回收站"),
        _ => None,
    })
}

pub(super) fn preflight(args: &DeleteArgs) -> anyhow::Result<()> {
    EntryRef::from(&args.path)
        .validate_non_root()
        .with_context(|| context(args))
}

pub(super) async fn execute(
    args: DeleteArgs,
    cloud: PersonalDrive<'_>,
    format: OutputFormat,
) -> anyhow::Result<DeleteOutput> {
    let mut options = RemoveOptions::default();
    options.recursive = args.recursive;
    let target = cloud
        .prepare_remove(&args.path, options)
        .await
        .with_context(|| context(&args))?;
    if !args.yes && !confirm(target.path(), target.is_directory(), format).await? {
        return Ok(DeleteOutput::cancelled(args.path));
    }

    debug!("准备删除云端条目 path={}", target.path());
    target.execute().await.with_context(|| context(&args))?;
    Ok(DeleteOutput::trashed(args.path))
}
