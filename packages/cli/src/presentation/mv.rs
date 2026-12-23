use super::Present;
use super::console::Console;
use super::operation::accepted;
use super::transfer::Transfers;

pub(crate) struct MvOutput {
    pub(crate) target: String,
    pub(crate) sources: Vec<String>,
}

impl Present for MvOutput {
    fn present(self: Box<Self>, console: Console, _transfers: &Transfers) -> anyhow::Result<()> {
        accepted(console, "已提交移动", &self.sources, &self.target)
    }
}
