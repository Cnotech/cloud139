use crate::presentation::CommandResult;
use cloud139::Cloud139;

pub(super) async fn execute(client: &Cloud139) -> anyhow::Result<CommandResult> {
    Ok(CommandResult::Quota(client.quota().await?))
}
