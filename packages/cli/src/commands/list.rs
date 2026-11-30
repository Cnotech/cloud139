use crate::cli::ListArgs;
use crate::debug;
use crate::presentation::console::Console;
use crate::presentation::list::{present_directory, present_tree};
use cloud139::Cloud139;
use cloud139::services::list::ListOptions;

impl<'a> From<&'a ListArgs> for ListOptions<'a> {
    fn from(args: &'a ListArgs) -> Self {
        Self {
            path: &args.path,
            page: args.page,
            page_size: args.page_size,
        }
    }
}

pub(super) async fn execute(
    args: ListArgs,
    cloud: &Cloud139,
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
    let result = cloud.list_with_options(&args).await?;
    present_directory(&result, (args.page, args.page_size), output, console)
}
