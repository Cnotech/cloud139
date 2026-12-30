use super::*;
use crate::commands::share::show::ShowOutput;
impl Present for ShowOutput {
    fn present(self: Box<Self>, c: Console, _: &Transfers) -> anyhow::Result<()> {
        let r = &self.0;
        let mut s = row(&r.summary);
        credentials(&mut s, r.url.as_deref(), r.code.as_deref(), r.auto_fill);
        let mut data = summary(&r.summary);
        data["action"] = json!("show");
        data["url"] = json!(r.url);
        data["code"] = json!(r.code);
        data["auto_fill"] = json!(r.auto_fill);
        emit(c, s, data)
    }
}
