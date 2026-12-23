use crate::cli::DownloadArgs;
use crate::presentation::download::DownloadOutput;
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
) -> anyhow::Result<DownloadOutput> {
    if args.get_url {
        return Ok(DownloadOutput::url(
            cloud.download_url(&args.remote_path).await?,
        ));
    }
    let path = cloud
        .download_with_destination(&args.remote_path, args.download_options())
        .await?;
    Ok(DownloadOutput::completed(
        path.to_string_lossy().into_owned(),
    ))
}
