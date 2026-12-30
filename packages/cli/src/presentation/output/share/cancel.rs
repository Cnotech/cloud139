use super::*;
use crate::commands::share::cancel::CancelOutput;
impl Present for CancelOutput {
    fn present(self: Box<Self>, c: Console, _: &Transfers) -> anyhow::Result<()> {
        let r = &self.0;
        let mut lines = vec![];
        let mut items = vec![];
        let mut failed = false;
        let mut unknown = false;
        for item in &r.items {
            let label = match item.status {
                CancelStatus::Cancelled => "已取消",
                CancelStatus::Failed => {
                    failed = true;
                    "取消失败"
                }
                CancelStatus::Unconfirmed => {
                    unknown = true;
                    "未确认"
                }
            };
            lines.push(format!("{label}  {}", item.id.as_str()));
            items.push(
                json!({"id":item.id.as_str(),"status":item.status,"error_code":item.error_code}),
            );
        }
        emit(
            c,
            lines.join("\n"),
            json!({"action":"cancel","items":items}),
        )?;
        if failed || unknown {
            return Err(crate::commands::share::cancel::Partial(if unknown {
                "share_unconfirmed"
            } else {
                "share_cancel_failed"
            })
            .into());
        }
        Ok(())
    }
}
