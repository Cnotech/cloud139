use crate::cli::DeleteArgs;
use crate::debug;
use crate::presentation::operation::OperationResult;
use cloud139::{PersonalDrive, RemoveOptions};

pub(super) fn preflight(args: &DeleteArgs) -> anyhow::Result<()> {
    PersonalDrive::validate_remove_path(&args.path)?;
    if !args.yes {
        anyhow::bail!(
            "未删除 {}，移入回收站需要 --yes 确认。如果目标是目录，还需指定 -r",
            args.path
        );
    }
    Ok(())
}

pub(super) async fn execute(
    args: DeleteArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<OperationResult> {
    debug!("准备删除云端条目 path={}", args.path);
    let mut options = RemoveOptions::default();
    options.recursive = args.recursive;
    cloud.remove_with_options(&args.path, options).await?;

    Ok(OperationResult::Trashed { path: args.path })
}
