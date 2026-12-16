use crate::cli::DownloadArgs;
use crate::presentation::operation::OperationResult;
use crate::success;
use cloud139::{DownloadOptions, PersonalDrive};
use std::path::Path;

impl DownloadArgs {
    pub(crate) fn download_options(&self) -> DownloadOptions<'_> {
        let mut options = DownloadOptions::default();
        options.local_path = self.local_path.as_deref().map(Path::new);
        options.recursive = self.recursive;
        options
    }
}

pub(super) async fn execute(
    args: DownloadArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<OperationResult> {
    cloud
        .download_with_options(&args.remote_path, args.download_options())
        .await?;
    success!("下载完成!");
    Ok(OperationResult::Completed)
}
