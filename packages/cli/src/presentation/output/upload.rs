use crate::presentation::Present;
use crate::presentation::console::Console;
use crate::presentation::error::{Diagnostics, with_subject};
use crate::presentation::operation::completed;
use crate::presentation::progress::transfer::Transfers;
use cloud139::upload::UploadIncomplete;

pub(crate) struct UploadOutput {
    pub(crate) path: String,
}

impl Present for UploadOutput {
    fn present(self: Box<Self>, console: Console, transfers: &Transfers) -> anyhow::Result<()> {
        completed(console, transfers, "上传完成", &self.path)
    }
}

pub(in crate::presentation) fn report_failures(
    result: &UploadIncomplete,
    diagnostics: &Diagnostics<'_>,
) {
    let mut summary = String::from("目录上传未完成");
    if result.uploaded > 0 {
        summary.push_str(&format!("，成功 {} 个", result.uploaded));
    }
    summary.push_str(&format!("，失败 {} 个", result.failures.len()));
    crate::error!("{}", with_subject(diagnostics.subject(), summary));
    let mut hints = result
        .failures
        .iter()
        .map(|failure| diagnostics.hint(&failure.error));
    let common = hints
        .next()
        .flatten()
        .filter(|first| hints.all(|hint| hint == Some(*first)));
    for failure in &result.failures {
        crate::error!(
            "上传 {} 失败  ·  {}",
            failure.path,
            diagnostics.message(&failure.error, None)
        );
        if common.is_none()
            && let Some(hint) = diagnostics.hint(&failure.error)
        {
            crate::logger::hint(hint);
        }
    }
    if let Some(hint) = common {
        crate::logger::hint(hint);
    }
}
