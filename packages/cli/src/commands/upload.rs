use crate::cli::UploadArgs;
use crate::presentation::operation::OperationResult;
use cloud139::{PersonalDrive, UploadOptions};

pub(super) async fn execute(
    args: UploadArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<OperationResult> {
    let mut options = UploadOptions::default();
    options.force = args.force;
    options.contents_only = args.local_path.ends_with(['/', '\\']);
    let path = cloud
        .upload_with_destination(&args.local_path, &args.remote_path, options)
        .await?;
    Ok(OperationResult::Completed { path })
}
