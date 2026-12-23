use crate::presentation::Present;
use crate::presentation::console::Console;
use crate::presentation::operation::batch_transfer;
use crate::presentation::progress::transfer::Transfers;

pub(crate) struct CpOutput {
    pub(crate) target: String,
    pub(crate) sources: Vec<String>,
}

impl Present for CpOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        batch_transfer(console, "复制完成", &self.sources, &self.target)
    }
}
