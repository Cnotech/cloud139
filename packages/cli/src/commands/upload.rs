use crate::cli::UploadArgs;
use crate::presentation::operation::OperationResult;
use cloud139::{Cloud139, UploadOptions};
use std::path::Path;

pub(super) fn supports_terminal_progress(args: &UploadArgs) -> bool {
    !Path::new(&args.local_path).is_dir()
}

pub(super) async fn execute(args: UploadArgs, cloud: &Cloud139) -> anyhow::Result<OperationResult> {
    cloud
        .upload_with_options(
            &args.local_path,
            &args.remote_path,
            UploadOptions { force: args.force },
        )
        .await?;
    Ok(OperationResult::Completed)
}
