use super::*;
use crate::commands::share::list::ListOutput;
impl Present for ListOutput {
    fn present(self: Box<Self>, c: Console, _: &Transfers) -> anyhow::Result<()> {
        let r = &self.0;
        let p = self.1;
        let mut s = if r.total == 0 {
            "暂无发出的分享".into()
        } else {
            format!("发出的分享  第 {} 页  共 {} 条", p.page, r.total)
        };
        for v in &r.items {
            s.push('\n');
            s.push_str(&row(v))
        }
        emit(
            c,
            s,
            json!({"action":"ls","page":p.page,"page_size":p.page_size,"total":r.total,"items":r.items.iter().map(summary).collect::<Vec<_>>()}),
        )
    }
}
