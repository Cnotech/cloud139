use crate::cli::SearchArgs;
use crate::error::{CommandExit, client_error_message};
use crate::presentation::CommandResult;
use cloud139::{PersonalDrive, SearchOptions};

pub(super) fn preflight(args: &SearchArgs) -> Result<SearchOptions, CommandExit> {
    let mut options = SearchOptions::default();
    options.page = args.page;
    options.page_size = args.page_size;
    options
        .validate(&args.keyword, &args.path)
        .map_err(|error| CommandExit::new(2, client_error_message(&error)))?;
    Ok(options)
}

pub(super) async fn execute(
    args: SearchArgs,
    options: SearchOptions,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<CommandResult> {
    let result = cloud
        .search_with_options(&args.keyword, &args.path, options)
        .await?;
    Ok(CommandResult::Search { result, args })
}
