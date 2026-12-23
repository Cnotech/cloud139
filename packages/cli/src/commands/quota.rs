use crate::presentation::{console::Console, quota::QuotaOutput};
use cloud139::Cloud139;

pub(super) async fn execute(client: &Cloud139, console: Console) -> anyhow::Result<()> {
    QuotaOutput::from(client.quota().await?).present(console)
}
