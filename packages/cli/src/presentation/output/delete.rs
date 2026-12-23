use crate::cli::OutputFormat;
use crate::presentation::Present;
use crate::presentation::console::{Console, icon};
use crate::presentation::operation::success;
use crate::presentation::progress::transfer::Transfers;
use serde::Serialize;
use std::io::{self, IsTerminal, Write};

#[derive(Serialize)]
pub(crate) struct DeleteOutput {
    status: DeleteStatus,
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum DeleteStatus {
    Cancelled,
    Trashed,
}

impl DeleteOutput {
    pub(crate) fn cancelled(path: String) -> Self {
        Self {
            status: DeleteStatus::Cancelled,
            path,
        }
    }

    pub(crate) fn trashed(path: String) -> Self {
        Self {
            status: DeleteStatus::Trashed,
            path,
        }
    }
}

impl Present for DeleteOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        if console.format != OutputFormat::Text {
            return console.result(self);
        }
        match self.status {
            DeleteStatus::Cancelled => {
                let stderr = io::stderr();
                let mark = if stderr.is_terminal() {
                    icon("🚫 ")
                } else {
                    ""
                };
                writeln!(stderr.lock(), "{mark}已取消删除")?;
                Ok(())
            }
            DeleteStatus::Trashed => success("已移入回收站", &self.path),
        }
    }
}
