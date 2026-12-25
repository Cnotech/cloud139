use super::{App, Dialog, Item, View, paths::cloud_parent};
use crate::protocol::Operation;
use crossterm::event::KeyCode::{self, Char, Delete, F};

pub(in crate::tui) struct FileMenu {
    pub title: &'static str,
    pub items: Vec<Item>,
    pub selected: usize,
    pub path_shortcut: bool,
    pub directory: String,
    pub actions: Vec<(&'static str, &'static str, KeyCode)>,
}

impl App {
    pub(super) fn file_menu(&mut self, items: Vec<Item>, more: bool) {
        let mut actions = Vec::new();
        let search = matches!(self.files.query, View::Search { .. });
        if more {
            actions.push(if search {
                ("手动输入路径", "e", Char('e'))
            } else {
                ("新建目录", "n", Char('n'))
            });
        }
        if items.len() == 1 {
            if search {
                actions.push(("打开所在目录", "l", Char('l')));
            }
            actions.push(("查看详情", "i", Char('i')));
        }
        if !items.is_empty() {
            let rename = ("重命名", "F2", F(2));
            if more && items.len() == 1 {
                actions.push(rename);
            }
            actions.push((
                if self.local {
                    "下载到本地"
                } else {
                    "下载到服务主机"
                },
                "d",
                Char('d'),
            ));
            if !more && items.len() == 1 {
                actions.push(rename);
            }
            actions.extend([
                ("复制到…", "c", Char('c')),
                ("移动到…", "m", Char('m')),
                ("移入回收站", "Del", Delete),
            ]);
        }
        if !actions.is_empty() {
            self.dialogs.push(Dialog::Files(FileMenu {
                title: if more { "更多操作" } else { "文件操作" },
                items,
                selected: 0,
                path_shortcut: more && !search,
                directory: self.cwd_cloud(),
                actions,
            }));
        }
    }

    pub(super) fn activate_file(&mut self, index: usize) {
        let Some(Dialog::Files(menu)) = self.dialogs.last() else {
            return;
        };
        let Some(&(_, _, code)) = menu.actions.get(index) else {
            return;
        };
        let Some(Dialog::Files(mut menu)) = self.dialogs.pop() else {
            return;
        };
        let op = match code {
            Char('n' | 'e') => {
                self.page_key(code);
                return;
            }
            Char('i') => {
                self.file_info(menu.items.remove(0), false);
                return;
            }
            Char('l') => {
                let path = &menu.items[0].path;
                self.navigate(
                    View::Directory(cloud_parent(path)),
                    Some(format!("path:{path}")),
                );
                return;
            }
            F(2) => Operation::Rename,
            Char('d') => Operation::Download,
            Char('c') => Operation::Copy,
            Char('m') => Operation::Move,
            Delete => Operation::Remove,
            _ => return,
        };
        self.operation(op, menu.items);
    }
}
