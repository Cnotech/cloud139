use crate::cli::ListArgs;
use crate::debug;
use crate::error::{CommandExit, client_error_message};
use crate::presentation::console::Console;
use crate::presentation::list::{present_directory, present_tree};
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
    console: Console,
) -> anyhow::Result<()> {
    debug!(
        "准备列出云端目录 path={} page={} page_size={}",
        args.path, args.page, args.page_size
    );
    let output = args.output.as_deref();
    if args.recursive {
        let results = cloud.list_recursive(&args.path).await?;
        return present_tree(&results, output, console);
    }
    let result = cloud.list_with_options(&args.path, options).await?;
    present_directory(&result, (args.page, args.page_size), output, console)
}
