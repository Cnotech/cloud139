use crate::cli::ListArgs;
use crate::debug;
use crate::error::{CommandExit, client_error_message};
use crate::presentation::CommandResult;
use cloud139::{ListOptions, PersonalDrive};

pub(super) fn preflight(args: &ListArgs) -> Result<ListOptions, CommandExit> {
    let options = ListOptions::default()
        .with_page(args.page)
        .with_page_size(args.page_size);
    if !args.recursive {
        options
            .validate()
            .map_err(|error| CommandExit::new(2, client_error_message(&error)))?;
    }
    Ok(options)
}

pub(super) async fn execute(
    args: ListArgs,
    options: ListOptions,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<CommandResult> {
    debug!(
        "准备列出云端目录 path={} page={} page_size={}",
        args.path, args.page, args.page_size
    );
    if args.recursive {
        return Ok(CommandResult::Tree {
            results: cloud.list_recursive(&args.path).await?,
            output: args.output,
        });
    }
    Ok(CommandResult::Directory {
        result: cloud.list_with_options(&args.path, options).await?,
        pagination: (args.page, args.page_size),
        output: args.output,
    })
}
