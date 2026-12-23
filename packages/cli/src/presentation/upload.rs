use super::Present;
use super::console::Console;
use super::operation::completed;
use super::transfer::Transfers;

pub(crate) struct UploadOutput {
    pub(crate) path: String,
}

impl Present for UploadOutput {
    fn present(self: Box<Self>, console: Console, transfers: &Transfers) -> anyhow::Result<()> {
        completed(console, transfers, "上传完成", &self.path)
    }
}
