use super::*;
use crate::commands::share::show::ShowOutput;
impl Present for ShowOutput {
    fn present(self: Box<Self>, c: Console, _: &Transfers) -> anyhow::Result<()> {
        let r = &self.0;
        let mut s = row(&r.summary);
        if !matches!(r.summary.status, Status::Expired | Status::Invalid) {
            credentials(&mut s, r.url.as_deref(), r.code.as_deref(), r.no_code);
        }
        let mut data = summary(&r.summary);
        data["action"] = json!("show");
        data["url"] = json!(r.url);
        data["code"] = json!(r.code);
        data["no_code"] = json!(r.no_code);
        emit(c, s, data)
    }
}
