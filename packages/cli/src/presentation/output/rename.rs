use crate::cli::OutputFormat;
use crate::presentation::Present;
use crate::presentation::console::Console;
use crate::presentation::operation::success;
use crate::presentation::progress::transfer::Transfers;
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct RenameOutput {
    status: RenameStatus,
    name: String,
    #[serde(skip)]
    source: String,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum RenameStatus {
    Unchanged,
    Renamed,
}

impl RenameOutput {
    pub(crate) fn new(source: String, name: String, changed: bool) -> Self {
        let status = if changed {
            RenameStatus::Renamed
        } else {
            RenameStatus::Unchanged
        };
        Self {
            status,
            name,
            source,
        }
    }
}

impl Present for RenameOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        if console.format != OutputFormat::Text {
            return console.result(self);
        }
        match self.status {
            RenameStatus::Unchanged => success("名称相同，无需重命名", &self.source),
            RenameStatus::Renamed => {
                success("重命名完成", &format!("{} → {}", self.source, self.name))
            }
        }
    }
}
