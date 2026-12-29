use crate::cli::DownloadArgs;
use crate::error::CommandContext;
use crate::presentation::output::download::DownloadOutput;
use anyhow::Context;
use cloud139::{EntryRef, PersonalDrive, download::DownloadOptions};
use std::path::Path;

impl DownloadArgs {
    pub(crate) fn download_options(&self) -> DownloadOptions<'_> {
        let mut options = DownloadOptions::default().with_recursive(self.recursive);
        if self.overwrite {
            options = options.with_conflict(cloud139::download::DownloadConflict::Overwrite);
        }
        match self.local_path.as_deref() {
            Some(path) => options.with_local_path(Path::new(path)),
            None => options,
        }
    }
}

fn context(args: &DownloadArgs) -> CommandContext {
    CommandContext::new(format!("远程源路径 {}", args.remote_path)).with_hint(|error| {
        match error.detail() {
            cloud139::ClientErrorDetail::UnsupportedDownloadDirectory => {
                Some("下载目录需要显式指定 -r / --recursive")
            }
            cloud139::ClientErrorDetail::LocalDirectoryConflict { .. } => {
                Some("请重命名已有条目或更换下载目标目录")
            }
            _ if error.kind() == cloud139::ClientErrorKind::FileConflict => {
                Some("如需替换本地同名文件，请指定 --overwrite")
            }
            _ => None,
        }
    })
}

pub(super) fn preflight(args: &DownloadArgs) -> anyhow::Result<()> {
    if args.get_url {
        EntryRef::from(&args.remote_path)
            .validate_non_root()
            .with_context(|| context(args))?;
    }
    Ok(())
}

pub(super) async fn execute(
    args: DownloadArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<DownloadOutput> {
    if args.get_url {
        let url = cloud
            .download_url(&args.remote_path)
            .await
            .with_context(|| context(&args))?;
        return Ok(DownloadOutput::url(url));
    }
    let path = cloud
        .download_with_options(&args.remote_path, args.download_options())
        .await
        .with_context(|| context(&args))?;
    Ok(DownloadOutput::completed(
        path.to_string_lossy().into_owned(),
    ))
}
