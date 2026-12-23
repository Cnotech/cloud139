use crate::cli::MkdirArgs;
use crate::presentation::mkdir::MkdirOutput;
use cloud139::PersonalDrive;

pub(super) async fn execute(
    args: MkdirArgs,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<MkdirOutput> {
    if args.parents {
        cloud.mkdir_all(&args.path).await?;
    } else {
        cloud.mkdir(&args.path).await?;
    }
    Ok(MkdirOutput { path: args.path })
}
