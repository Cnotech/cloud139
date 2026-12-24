//! 回收站的交互演示。记录独立于原路径，目录与其内容一起还原或删除。
use crate::{
    app::{App, Modal},
    model::{Drive, Item},
};
use std::collections::HashSet;

pub struct TrashEntry {
    pub id: usize,
    pub item: Item,
    pub checked: bool,
    pub deleted: &'static str,
    pub days: u8,
    children: Vec<Item>,
}

impl TrashEntry {
    pub fn new(id: usize, item: Item, children: Vec<Item>) -> Self {
        Self {
            id,
            item,
            children,
            checked: false,
            deleted: "今天 14:38",
            days: 15,
        }
    }

    pub fn samples() -> Vec<Self> {
        [
            ("/项目/设计素材/旧版设计稿.zip", "68 MB", "12-21 10:21", 12),
            ("/项目/临时素材", "-", "12-21 09:54", 12),
            ("/个人文档/报价单.pdf", "1.4 MB", "12-18 15:38", 9),
            ("/项目/演示录屏.mov", "218 MB", "12-10 11:15", 1),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (path, size, deleted, days))| {
            let item = Item::new(path, size);
            let children = if item.folder() {
                vec![Item::new(format!("{path}/封面.jpg"), "1 MB")]
            } else {
                vec![]
            };
            Self {
                deleted,
                days,
                ..Self::new(i + 1, item, children)
            }
        })
        .collect()
    }
}

impl Drive {
    // 演示还原到原位置。整批预检通过后才修改文件树，不覆盖同名项。
    fn restore(&mut self, ids: &HashSet<usize>) -> Result<(), &'static str> {
        let mut paths: HashSet<_> = self.files.iter().map(|item| item.path.as_str()).collect();
        let mut folders: HashSet<_> = self
            .files
            .iter()
            .filter(|item| item.folder())
            .map(|item| item.path.as_str())
            .collect();
        let mut items = vec![];
        for entry in self.trash.iter().filter(|e| ids.contains(&e.id)) {
            for item in std::iter::once(&entry.item).chain(&entry.children) {
                if !paths.insert(&item.path) {
                    return Err("原位置有同名项，本次未还原");
                }
                if item.folder() {
                    folders.insert(&item.path);
                }
                items.push(item);
            }
        }
        if items
            .iter()
            .any(|item| !item.parent().is_empty() && !folders.contains(item.parent()))
        {
            return Err("原目录不存在，请先还原上级目录");
        }
        let restored = items.into_iter().cloned().collect::<Vec<_>>();
        self.files.splice(0..0, restored);
        self.refresh();
        Ok(())
    }
}

impl App {
    pub fn toggle_trash(&mut self, index: usize) {
        if let Some(entry) = self.drive.trash.get_mut(index) {
            self.cursor = index;
            entry.checked = !entry.checked;
        }
    }

    pub fn confirm_trash(&mut self, title: &'static str, previous: Option<Modal>) {
        let trash = &self.drive.trash;
        let checked = trash.iter().any(|entry| entry.checked);
        let clear = title == "清空回收站";
        if trash.is_empty() || (clear && checked) {
            return;
        }
        let button = match title {
            "还原" => "确认还原",
            "永久删除" => "确认删除",
            _ => "确认清空",
        };
        let mut m = Modal::new(title, vec![], vec!["取消", button]);
        // 详情只操作正在查看的条目，列表则优先使用勾选集合。
        for (i, entry) in trash.iter().enumerate() {
            let selected = if previous.is_none() && checked {
                entry.checked
            } else {
                i == self.cursor
            };
            if clear || selected {
                m.trash_ids.push(entry.id);
                m.targets.push(entry.item.clone());
            }
        }
        if !m.trash_ids.is_empty() {
            m.previous = previous.map(Box::new);
            self.modal = Some(m);
        }
    }

    pub fn apply_trash(&mut self, mut m: Modal) {
        let ids: HashSet<_> = m.trash_ids.iter().copied().collect();
        let trash = &self.drive.trash;
        if ids.is_empty()
            || trash.iter().filter(|e| ids.contains(&e.id)).count() != ids.len()
            || (m.title == "清空回收站" && ids.len() != trash.len())
        {
            self.message = "回收站已变化，请重新选择".into();
            self.cursor = self.cursor.min(trash.len().saturating_sub(1));
            return;
        }
        if m.title == "还原"
            && let Err(msg) = self.drive.restore(&ids)
        {
            m.error = msg.into();
            m.choice = 0;
            self.modal = Some(m);
            return;
        }
        self.drive.trash.retain(|entry| !ids.contains(&entry.id));
        self.cursor = self.cursor.min(self.drive.trash.len().saturating_sub(1));
        self.message = match m.title {
            "还原" => format!("已还原 {} 项到原位置", ids.len()),
            "清空回收站" => "已清空回收站".into(),
            _ => format!("已永久删除 {} 项", ids.len()),
        };
    }
}
