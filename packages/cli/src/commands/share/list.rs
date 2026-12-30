use cloud139::{PersonalDrive, share::*};
pub(crate) struct ListOutput(pub ShareList, pub crate::cli::Pagination);
pub(super) async fn execute(
    drive: PersonalDrive<'_>,
    range: SharePage,
    p: crate::cli::Pagination,
) -> anyhow::Result<ListOutput> {
    Ok(ListOutput(drive.list_shares(range).await?, p))
}
