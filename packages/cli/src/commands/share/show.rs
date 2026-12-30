use cloud139::{PersonalDrive, share::*};
pub(crate) struct ShowOutput(pub ShareDetail);
pub(super) async fn execute(drive: PersonalDrive<'_>, id: &ShareId) -> anyhow::Result<ShowOutput> {
    Ok(ShowOutput(drive.share_detail(id).await?))
}
