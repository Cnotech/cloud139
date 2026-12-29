use crate::cli::UploadArgs;
use crate::error::CommandContext;
use crate::presentation::output::upload::UploadOutput;
use anyhow::Context;
use cloud139::{ClientError, PersonalDrive, upload::UploadOptions};

pub(super) async fn execute(
    args: UploadArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<UploadOutput> {
    let options = UploadOptions::default()
        .with_conflict(super::conflict_policy(args.force))
        .with_contents_only(args.local_path.ends_with(['/', '\\']));
    let path = cloud
        .upload_with_options(&args.local_path, &args.remote_path, options)
        .await
        .with_context(|| {
            CommandContext::new(format!(
                "本地源路径 {}",
                cloud139::display_path(&args.local_path)
            ))
            .with_hint(hint)
        })?;
    Ok(UploadOutput { path })
}

fn hint(error: &ClientError) -> Option<&'static str> {
    match error.detail() {
        cloud139::ClientErrorDetail::FileConflict { .. } => {
            Some("如需由云端为同名新文件分配名称，请使用 --force 参数确认继续")
        }
        cloud139::ClientErrorDetail::RemoteNotDirectory { .. } => {
            Some("请重命名已有文件或更换上传目标目录")
        }
        cloud139::ClientErrorDetail::UploadDirectoryNotFound { .. } => {
            Some("请先用 cloud139 mkdir -p 创建远程目录，或指定已有目录下的文件名")
        }
        _ => None,
    }
}
