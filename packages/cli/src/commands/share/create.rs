use cloud139::{PersonalDrive, share::*};
pub(crate) struct CreateOutput(pub CreatedShare);
pub(super) async fn execute(
    drive: PersonalDrive<'_>,
    entries: &[cloud139::EntryRef<'_>],
    options: ShareOptions,
) -> anyhow::Result<CreateOutput> {
    Ok(CreateOutput(drive.create_share(entries, options).await?))
}
