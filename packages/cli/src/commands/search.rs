use crate::cli::SearchArgs;
use crate::error::{CommandContext, CommandExit};
use crate::presentation::output::search::SearchOutput;
use anyhow::Context;
use cloud139::{PersonalDrive, search::SearchOptions};

pub(super) fn preflight(args: &SearchArgs) -> Result<SearchOptions, CommandExit> {
    let mut options = SearchOptions::default();
    options.page = args.page;
    options.page_size = args.page_size;
    options
        .validate(&args.keyword, &args.path)
        .map_err(CommandExit::invalid_arguments)?;
    Ok(options)
}

pub(super) async fn execute(
    args: SearchArgs,
    options: SearchOptions,
    cloud: PersonalDrive<'_>,
) -> anyhow::Result<SearchOutput> {
    let result = cloud
        .search_with_options(&args.keyword, &args.path, options)
        .await
        .with_context(|| search_context(&args))?;
    Ok(SearchOutput { result, args })
}

fn search_context(args: &SearchArgs) -> CommandContext {
    CommandContext::new(format!("远程搜索目录 {}", args.path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn search_reports_only_the_remote_directory() {
        let args = SearchArgs::parse_from(["search", "private-keyword", "/docs"]);
        let error = anyhow::Error::new(cloud139::ClientError::new(
            cloud139::ClientErrorDetail::FileNotFound,
        ))
        .context(search_context(&args));
        assert_eq!(error.to_string(), "远程搜索目录 /docs");
        assert!(!format!("{error:#}").contains("private-keyword"));
    }
}
