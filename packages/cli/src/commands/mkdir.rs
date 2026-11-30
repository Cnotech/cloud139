use crate::cli::MkdirArgs;
use crate::presentation::operation::OperationResult;
use cloud139::Cloud139;
use cloud139::services::mkdir::MkdirMode;

pub(super) async fn execute(args: MkdirArgs, cloud: &Cloud139) -> anyhow::Result<OperationResult> {
    let mode = if args.parents {
        MkdirMode::Parents
    } else {
        MkdirMode::Single
    };
    cloud.mkdir(&args.path, mode).await?;
    Ok(OperationResult::DirectoryReady { path: args.path })
}
