use crate::cli::DeleteArgs;
use crate::presentation::operation::OperationResult;
use crate::{debug, info, success, warn};
use cloud139::{PersonalDrive, RemoveOptions};

pub(super) fn preflight(args: &DeleteArgs) -> anyhow::Result<()> {
    PersonalDrive::validate_remove_path(&args.path)?;
    if !args.yes {
        warn!("此操作会将文件或目录移动到回收站");
        info!("使用 --yes 参数确认删除；目录还需要 -r");
        anyhow::bail!("请使用 --yes 参数确认删除");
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

    success!("文件或目录已移动到回收站");

    Ok(OperationResult::Trashed { path: args.path })
}
