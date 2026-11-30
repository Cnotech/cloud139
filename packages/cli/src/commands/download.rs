use crate::cli::DownloadArgs;
use crate::presentation::operation::OperationResult;
use crate::success;
use cloud139::{Cloud139, DownloadOptions};

pub(super) async fn execute(
    args: DownloadArgs,
    cloud: &Cloud139,
) -> anyhow::Result<OperationResult> {
    cloud
        .download_with_options(
            &args.remote_path,
            DownloadOptions {
                local_path: args.local_path.as_deref(),
                recursive: args.recursive,
            },
        )
        .await?;
    success!("下载完成!");
    Ok(OperationResult::Completed)
}
