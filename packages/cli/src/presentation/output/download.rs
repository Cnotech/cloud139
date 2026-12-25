use crate::cli::OutputFormat;
use crate::presentation::Present;
use crate::presentation::console::{Console, stdout_text, visible};
use crate::presentation::operation::completed;
use crate::presentation::progress::transfer::Transfers;
use serde_json::json;

pub(crate) struct DownloadOutput(Download);

enum Download {
    File(String),
    Url(String),
}

impl DownloadOutput {
    pub(crate) fn completed(path: String) -> Self {
        Self(Download::File(path))
    }

    pub(crate) fn url(url: String) -> Self {
        Self(Download::Url(url))
    }
}

impl Present for DownloadOutput {
    fn present(self: Box<Self>, console: Console, transfers: &Transfers) -> anyhow::Result<()> {
        match self.0 {
            Download::File(path) => completed(
                console,
                transfers,
                "下载完成",
                cloud139::display_path(&path),
            ),
            Download::Url(url) if console.format == OutputFormat::Text => {
                stdout_text(|out, _| writeln!(out, "{}", visible(&url)))?;
                Ok(())
            }
            Download::Url(url) => console.result(json!({"status": "url_resolved", "url": url})),
        }
    }
}
