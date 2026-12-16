use crate::cli::MkdirArgs;
use crate::presentation::operation::OperationResult;
use cloud139::PersonalDrive;

pub(super) async fn execute(
    args: MkdirArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<OperationResult> {
    if args.parents {
        cloud.mkdir_all(&args.path).await?;
    } else {
        cloud.mkdir(&args.path).await?;
    }
    Ok(OperationResult::DirectoryReady { path: args.path })
}
