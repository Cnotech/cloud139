use super::{App, Dialog, Item, Notice, View, paths::cloud_parent};
use crate::protocol::Operation;
use crossterm::event::KeyCode::{self, Char, Delete, F};

pub(in crate::tui) struct FileMenu {
    pub title: &'static str,
    pub items: Vec<Item>,
    pub selected: usize,
    pub directory_start: usize,
    pub footer_start: usize,
    pub directory: String,
    pub actions: Vec<(&'static str, &'static str, KeyCode)>,
    pub notice: Option<Notice>,
}

impl App {
    pub(super) fn file_menu(&mut self, items: Vec<Item>, more: bool) {
        let mut actions = Vec::new();
        let search = matches!(self.files.query, View::Search { .. });
        if items.len() == 1 {
            actions.push(("查看详情", "i", Char('i')));
        }
        if !items.is_empty() {
            actions.push(("下载", "d", Char('d')));
            if more {
                actions.push(("复制路径", "p", Char('p')));
            }
            if items.len() == 1 {
                if search {
                    actions.push(("打开所在目录", "l", Char('l')));
                }
                actions.push(("重命名", "F2", F(2)));
            }
            actions.extend([
                ("复制到…", "c", Char('c')),
                ("移动到…", "m", Char('m')),
                ("移入回收站", "Del", Delete),
            ]);
        }
        let directory_start = actions.len();
        if more && !search {
            actions.extend([("新建文件夹", "n", Char('n')), ("上传", "u", Char('u'))]);
            if self.can_sort() {
                actions.push(("排序方式…", "s", Char('s')));
            }
        }
        let footer_start = actions.len();
        if more {
            actions.extend([("已发出", "h", Char('h')), ("打开链接", "o", Char('o'))]);
        }
        if !items.is_empty() {
            actions.push(("生成链接", "g", Char('g')));
        }
        if !actions.is_empty() {
            self.dialogs.push(Dialog::Files(FileMenu {
                title: if more { "更多操作" } else { "文件操作" },
                items,
                selected: 0,
                directory_start,
                footer_start,
                directory: self.cwd_cloud(),
                actions,
                notice: None,
            }));
        }
    }

    pub(super) fn activate_file(&mut self, index: usize) {
        let Some(Dialog::Files(menu)) = self.dialogs.last_mut() else {
            return;
        };
        let Some(&(_, _, code)) = menu.actions.get(index) else {
            return;
        };
        if code == Char('p') {
            menu.selected = index;
            self.clipboard = Some(
                menu.items
                    .iter()
                    .map(|item| item.path.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            return;
        }
        let Some(Dialog::Files(mut menu)) = self.dialogs.pop() else {
            return;
        };
        let op = match code {
            Char('g') => {
                self.start_share(menu.items, super::share::Mode::Settings);
                return;
            }
            Char('n' | 'u' | 's' | 'h' | 'o') => {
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
