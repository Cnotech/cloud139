use cloud139::{PersonalDrive, share::*};
pub(crate) struct CancelOutput(pub CancelReport);
pub(super) async fn execute(
    drive: PersonalDrive<'_>,
    ids: &[ShareId],
) -> anyhow::Result<CancelOutput> {
    Ok(CancelOutput(drive.cancel_shares(ids).await?))
}
#[derive(Debug, thiserror::Error)]
#[error("{0}  ·  部分分享未能确认取消，请核对发出记录")]
pub(crate) struct Partial(pub &'static str);
