use crate::cli::ListArgs;
use crate::debug;
use crate::error::{CommandExit, client_error_message};
use crate::presentation::list::ListOutput;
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
) -> anyhow::Result<ListOutput> {
    debug!(
        "准备列出云端目录 path={} page={} page_size={}",
        args.path, args.page, args.page_size
    );
    if args.recursive {
        let results = cloud.list_recursive(&args.path).await?;
        return Ok(ListOutput::tree(results, args.output));
    }
    let result = cloud.list_with_options(&args.path, options).await?;
    Ok(ListOutput::directory(
        result,
        (args.page, args.page_size),
        args.output,
    ))
}
