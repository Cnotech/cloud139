use crate::presentation::Present;
use crate::presentation::console::Console;
use crate::presentation::operation::batch_transfer;
use crate::presentation::progress::transfer::Transfers;

pub(crate) struct MvOutput {
    pub(crate) target: String,
    pub(crate) sources: Vec<String>,
}

impl Present for MvOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        batch_transfer(console, "移动完成", &self.sources, &self.target)
    }
}
