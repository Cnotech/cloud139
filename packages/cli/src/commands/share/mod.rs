use crate::{
    cli::{OutputFormat, Pagination, ShareCommand, ShareExpiry},
    error::CommandExit,
    presentation::{Present, prompt::share as prompt},
};
use cloud139::{ClientError, Cloud139, EntryRef, share::*};
pub(crate) mod cancel;
pub(crate) mod create;
pub(crate) mod list;
pub(crate) mod open;
pub(crate) mod show;

fn page(p: Pagination) -> Result<SharePage, CommandExit> {
    SharePage::new(p.page, p.page_size).map_err(CommandExit::invalid_arguments)
}
pub(super) async fn execute(
    command: ShareCommand,
    client: impl Future<Output = anyhow::Result<Cloud139>>,
    format: OutputFormat,
) -> anyhow::Result<Box<dyn Present>> {
    let invalid = CommandExit::invalid_arguments;
    let result: Box<dyn Present> = match command {
        ShareCommand::Create {
            paths,
            expires,
            auto_fill,
        } => {
            let entries = paths.iter().map(EntryRef::from).collect::<Vec<_>>();
            for e in &entries {
                e.validate_non_root().map_err(invalid)?
            }
            if entries
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != entries.len()
            {
                return Err(CommandExit::new(2, "不能重复选择同一路径").into());
            }
            let expires = match expires {
                ShareExpiry::Forever => Expiry::Forever,
                ShareExpiry::Day => Expiry::Day,
                ShareExpiry::Week => Expiry::Week,
            };
            Box::new(
                create::execute(
                    client.await?.personal(),
                    &entries,
                    ShareOptions { expires, auto_fill },
                )
                .await?,
            )
        }
        ShareCommand::Ls(p) => {
            let range = page(p)?;
            Box::new(list::execute(client.await?.personal(), range, p).await?)
        }
        ShareCommand::Show { id } => {
            let id = ShareId::parse(&id).map_err(invalid)?;
            Box::new(show::execute(client.await?.personal(), &id).await?)
        }
        ShareCommand::Open {
            link,
            path,
            code,
            code_stdin,
            page: p,
        } => {
            let range = page(p)?;
            validate_directory(&path).map_err(invalid)?;
            let mut input = ShareLink::parse(&link, code.as_deref()).map_err(invalid)?;
            if code_stdin {
                if input.has_code() {
                    return Err(CommandExit::new(2, "提取码来源冲突").into());
                }
                input = input.with_code(&prompt::line()?).map_err(invalid)?;
            }
            Box::new(open::execute(client.await?.personal(), input, &path, range, p, format).await?)
        }
        ShareCommand::Cancel { ids, yes } => {
            let ids = ids
                .iter()
                .map(|id| ShareId::parse(id))
                .collect::<Result<Vec<_>, ClientError>>()
                .map_err(invalid)?;
            if !yes || ids.iter().collect::<std::collections::HashSet<_>>().len() != ids.len() {
                return Err(CommandExit::new(2, "请指定不重复的分享 ID，并用 --yes 确认").into());
            }
            Box::new(cancel::execute(client.await?.personal(), &ids).await?)
        }
    };
    Ok(result)
}
