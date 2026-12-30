use super::*;
use crate::commands::share::open::OpenOutput;
impl Present for OpenOutput {
    fn present(self: Box<Self>, c: Console, _: &Transfers) -> anyhow::Result<()> {
        let r = &self.0;
        let p = self.1;
        let mut s = format!(
            "{}  {}  {}  第 {} 页",
            visible(&r.name),
            expiry(r.permanent, r.expires_at),
            visible(&r.path),
            p.page
        );
        if let Some(n) = r.total {
            s.push_str(&format!("  共 {n} 项"))
        }
        let mut items = vec![];
        for item in &r.items {
            let folder = item.kind == cloud139::EntryKind::Folder;
            s.push_str(&format!(
                "\n{}  {}  {}{}",
                item.size
                    .map(|n| format!("{n} B"))
                    .unwrap_or_else(|| "-".into()),
                date(item.modified_at),
                visible(&item.name),
                if folder { "/" } else { "" }
            ));
            items.push(json!({"name":item.name,"path":item.path,"kind":if folder{"folder"}else{"file"},"size":item.size,"modified_at":time(item.modified_at)}));
        }
        emit(
            c,
            s,
            json!({"action":"open","name":r.name,"permanent":r.permanent,"expires_at":time(r.expires_at),"path":r.path,"page":p.page,"page_size":p.page_size,"total":r.total,"items":items}),
        )
    }
}
