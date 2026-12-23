use crate::cli::OutputFormat;
use crate::presentation::Present;
use crate::presentation::console::Console;
use crate::presentation::operation::{directory, success};
use crate::presentation::progress::transfer::Transfers;
use serde::Serialize;

#[derive(Serialize)]
#[serde(tag = "status", rename = "directory_ready")]
pub(crate) struct MkdirOutput {
    pub(crate) path: String,
}

impl Present for MkdirOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        if console.format != OutputFormat::Text {
            return console.result(self);
        }
        success("目录已就绪", &directory(&self.path))
    }
}
