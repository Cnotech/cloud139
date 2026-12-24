use crate::cli::ListArgs;
use crate::debug;
use crate::error::{CommandContext, CommandExit};
use crate::presentation::output::list::ListOutput;
use anyhow::Context;
use cloud139::{PersonalDrive, list::ListOptions};

pub(super) fn preflight(args: &ListArgs) -> Result<ListOptions, CommandExit> {
    let options = ListOptions::default()
        .with_page(args.page)
        .with_page_size(args.page_size);
    if !args.recursive {
        options.validate().map_err(CommandExit::invalid_arguments)?;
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
    let context = || CommandContext::new(format!("远程目录 {}", args.path));
    if args.recursive {
        let results = cloud
            .list_recursive(&args.path)
            .await
            .with_context(context)?;
        return Ok(ListOutput::tree(results, args.output));
    }
    let result = cloud
        .list_with_options(&args.path, options)
        .await
        .with_context(context)?;
    Ok(ListOutput::directory(
        result,
        (args.page, args.page_size),
        args.output,
    ))
}
