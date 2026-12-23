use crate::cli::{DeleteArgs, OutputFormat};
use crate::debug;
use crate::presentation::confirmation;
use crate::presentation::operation::OperationResult;
use cloud139::{PersonalDrive, RemoveOptions};

pub(super) async fn execute(
    args: DeleteArgs,
    cloud: PersonalDrive<'_>,
    format: OutputFormat,
) -> anyhow::Result<OperationResult> {
    let mut options = RemoveOptions::default();
    options.recursive = args.recursive;
    let target = cloud.prepare_remove(&args.path, options).await?;
    if !args.yes && !confirmation::remove(target.path(), target.is_directory(), format).await? {
        return Ok(OperationResult::Cancelled { path: args.path });
    }

    debug!("准备删除云端条目 path={}", target.path());
    target.execute().await?;
    Ok(OperationResult::Trashed { path: args.path })
}
