use super::*;
use crate::commands::share::create::CreateOutput;
impl Present for CreateOutput {
    fn present(self: Box<Self>, c: Console, _: &Transfers) -> anyhow::Result<()> {
        let r = &self.0;
        let mut s = format!(
            "分享 ID  {}\n已分享 {} 项  {}",
            r.id.as_str(),
            r.item_count,
            match r.expires {
                Expiry::Day => "1 天",
                Expiry::Week => "7 天",
                Expiry::Forever => "长期有效",
            }
        );
        if r.expires_at.is_some() {
            s.push_str(&format!("  到期 {}", date(r.expires_at)))
        }
        credentials(&mut s, Some(&r.url), r.code.as_deref(), Some(r.auto_fill));
        emit(
            c,
            s,
            json!({"action":"create","id":r.id.as_str(),"url":r.url,"code":r.code,"expires":r.expires,"expires_at":time(r.expires_at),"auto_fill":r.auto_fill,"item_count":r.item_count}),
        )
    }
}
