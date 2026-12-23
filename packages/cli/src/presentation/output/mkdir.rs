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
    #[serde(skip)]
    pub(crate) created: bool,
}

impl Present for MkdirOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        if console.format != OutputFormat::Text {
            return console.result(self);
        }
        let label = if self.created {
            "已创建目录"
        } else {
            "目录已存在"
        };
        success(label, &directory(&self.path))
    }
}
