use super::Present;
use super::console::Console;
use super::operation::{directory, success};
use super::transfer::Transfers;
use crate::cli::OutputFormat;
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
