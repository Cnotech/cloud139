use crate::presentation::output::quota::QuotaOutput;
use cloud139::Cloud139;

pub(super) async fn execute(client: &Cloud139) -> anyhow::Result<QuotaOutput> {
    Ok(client.quota().await?.into())
}
