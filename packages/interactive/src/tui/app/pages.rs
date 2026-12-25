use super::{
    App, Choice, Field, Filter, Page, PickPurpose, Row, Status, View, input::movement,
    paths::cloud_parent,
};
use crate::protocol::{Action, Operation, Scope, Write};
use crossterm::event::KeyCode;

impl App {
    pub(in super::super) fn toolbar(&self) -> Vec<(char, &'static str)> {
        match self.page {
            Page::Files => vec![
                ('/', "搜索"),
                ('e', "路径"),
                ('u', "上传"),
                ('d', "下载"),
                ('n', "新建"),
                ('r', "刷新"),
            ],
            Page::Transfers => {
                let mut tools = vec![('f', "筛选"), ('p', "暂停／继续全部")];
                if self.totals.running + self.totals.waiting + self.totals.paused > 0
                    || self.tasks.iter().any(|task| {
                        matches!(
                            task.status,
                            Status::Waiting | Status::Running | Status::Paused
                        )
                    })
                {
                    tools.push(('x', "取消全部"));
                }
                if self.totals.has_done || self.tasks.iter().any(|task| task.status == Status::Done)
                {
                    tools.push(('c', "清除已完成"));
                }
                tools
            }
            Page::Sync => vec![('n', "新建规则")],
            Page::Trash => vec![('r', "还原"), ('x', "永久删除"), ('g', "刷新")],
            Page::Settings => vec![],
        }
    }

    pub(super) fn set_page(&mut self, page: Page) {
        self.page = page;
        self.tools = None;
        if page == Page::Trash && self.trash.page == 0 {
            self.browse(self.trash.id, 1);
        }
    }

    pub(super) fn page_key(&mut self, key: KeyCode) {
        if !self.ready() {
            return;
        }
        let count = match self.page {
            Page::Files => self.files.count(self.has_parent()),
            Page::Transfers => self.filtered_tasks().count(),
            Page::Sync => self.rules.len(),
            Page::Trash => self.trash.count(false),
            Page::Settings => 4,
        };
        if let Some(delta) = movement(key) {
            self.page_cursor().shift(delta, count);
            return;
        }
        match self.page {
            Page::Files => self.files_key(key),
            Page::Transfers => self.transfer_key(key),
            Page::Sync => self.sync_key(key),
            Page::Trash => self.trash_key(key),
            Page::Settings => self.settings_key(key),
        }
    }

    pub(super) fn page_cursor(&mut self) -> &mut super::Cursor {
        match self.page {
            Page::Files => &mut self.files.cursor,
            Page::Transfers => &mut self.transfer,
            Page::Sync => &mut self.sync,
            Page::Trash => &mut self.trash.cursor,
            Page::Settings => &mut self.settings,
        }
    }

    fn files_key(&mut self, key: KeyCode) {
        let parent = self.has_parent();
        match key {
            KeyCode::Enter if self.files.stale && self.files.error.is_some() => {
                self.browse(self.files.id, 1)
            }
            KeyCode::Enter => match self.files.row(self.files.cursor.index, parent) {
                Some(Row::Parent) => self.up_files(),
                Some(Row::More) => self.browse(self.files.id, self.files.page + 1),
                Some(Row::Entry(item)) if item.dir => {
                    self.navigate(View::Directory(item.path.clone()), None)
                }
                Some(Row::Entry(item)) if !self.files.stale => self.file_menu(vec![item.clone()]),
                None if self.files.error.is_some() => {
                    self.browse(self.files.id, self.files.page + 1)
                }
                _ => {}
            },
            KeyCode::Backspace => self.up_files(),
            KeyCode::Esc if !self.files.checked.is_empty() => self.files.checked.clear(),
            KeyCode::Esc => self.up_files(),
            KeyCode::Char(' ') => self.files.toggle(parent),
            KeyCode::Char('e') => self.text_input("云端路径", Field::Path, self.cwd_cloud()),
            KeyCode::Char('/') => {
                self.text_input("搜索关键词", Field::Search { scoped: false }, String::new())
            }
            KeyCode::Char('r') | KeyCode::F(5) => {
                self.refresh_files();
                self.outgoing.push(super::Request::Quota);
            }
            KeyCode::Char('u') => {
                self.picker(PickPurpose::Source, View::Local(self.initial_local()))
            }
            KeyCode::Char('n') if matches!(self.files.query, View::Directory(_)) => {
                self.operation(Operation::Mkdir, Vec::new())
            }
            KeyCode::Char('d') => self.operation(Operation::Download, self.files.selection(parent)),
            KeyCode::Char('c') => self.operation(Operation::Copy, self.files.selection(parent)),
            KeyCode::Char('v') => self.operation(Operation::Move, self.files.selection(parent)),
            KeyCode::Delete => self.operation(Operation::Remove, self.files.selection(parent)),
            KeyCode::Char('a') => self.file_menu(self.files.selection(parent)),
            KeyCode::Char('i') => {
                if !self.files.stale
                    && let Some(item) = self.files.focused(parent)
                {
                    self.file_info(item.clone(), false);
                }
            }
            KeyCode::Char('l') if matches!(self.files.query, View::Search { .. }) => {
                if let Some(item) = self.files.focused(parent) {
                    let anchor = format!("path:{}", item.path);
                    self.navigate(View::Directory(cloud_parent(&item.path)), Some(anchor));
                }
            }
            _ => {}
        }
    }

    fn transfer_key(&mut self, key: KeyCode) {
        let task = self.filtered_tasks().nth(self.transfer.index).cloned();
        let all_running = self.totals.running + self.totals.waiting > 0
            || self
                .tasks
                .iter()
                .any(|task| matches!(task.status, Status::Waiting | Status::Running));
        match key {
            KeyCode::Enter => {
                if let Some(task) = task {
                    self.task_info(task);
                }
            }
            KeyCode::Char('[') if self.totals.page > 0 => self.task_page(self.totals.page - 1),
            KeyCode::Char(']') if self.totals.more => self.task_page(self.totals.page + 1),
            KeyCode::Char('f') => {
                self.filter = self.filter.next();
                self.task_page(0);
            }
            KeyCode::Esc => {
                self.transfer_scope = None;
                self.rule_scope = None;
                self.filter = Filter::All;
                self.task_page(0);
            }
            KeyCode::Char('p') => {
                let action = if all_running {
                    Action::Pause
                } else {
                    Action::Resume
                };
                self.write(Write::Control {
                    scope: Scope::All,
                    action,
                    revision: self.revision,
                });
            }
            KeyCode::Char(' ') => {
                if let Some(task) = task {
                    let action = match task.status {
                        Status::Waiting | Status::Running => Action::Pause,
                        Status::Paused => Action::Resume,
                        _ => return,
                    };
                    self.write(Write::Control {
                        scope: Scope::Task(task.id),
                        action,
                        revision: task.revision,
                    });
                }
            }
            KeyCode::Char('x') if self.toolbar().iter().any(|(key, _)| *key == 'x') => self
                .confirm_control(
                    "取消全部传输",
                    "取消整个队列中尚未结束的传输。服务会核查已提交的步骤。".into(),
                    Scope::All,
                    Action::Cancel,
                    self.revision,
                ),
            KeyCode::Char('c') if self.toolbar().iter().any(|(key, _)| *key == 'c') => self
                .confirm_control(
                    "清除已完成",
                    "清除已完成的记录，保留文件与未确认任务。".into(),
                    Scope::All,
                    Action::Clear,
                    self.revision,
                ),
            _ => {}
        }
    }

    fn sync_key(&mut self, key: KeyCode) {
        match key {
            KeyCode::Enter => {
                if let Some(rule) = self.rules.get(self.sync.index) {
                    self.rule_info(rule.clone());
                }
            }
            KeyCode::Char('n') => self.dialog(
                "新建单向同步规则",
                vec!["选择规则方向与要修改的一侧。".into()],
                vec![
                    ("取消", Choice::Close),
                    ("本机 → 云端", Choice::NewRule(true)),
                    ("云端 → 本机", Choice::NewRule(false)),
                ],
                false,
            ),
            _ => {}
        }
    }

    fn trash_key(&mut self, key: KeyCode) {
        match key {
            KeyCode::Enter if self.trash.stale && self.trash.error.is_some() => {
                self.browse(self.trash.id, 1)
            }
            KeyCode::Enter => match self.trash.row(self.trash.cursor.index, false) {
                Some(Row::Entry(item)) if !self.trash.stale => self.file_info(item.clone(), true),
                Some(Row::More) => self.browse(self.trash.id, self.trash.page + 1),
                None if self.trash.error.is_some() => {
                    self.browse(self.trash.id, self.trash.page + 1)
                }
                _ => {}
            },
            KeyCode::Char(' ') => self.trash.toggle(false),
            KeyCode::Esc => self.trash.checked.clear(),
            KeyCode::Char('g') | KeyCode::F(5) => self.refresh_trash(),
            KeyCode::Char('r') => self.operation(Operation::Restore, self.trash.selection(false)),
            KeyCode::Delete | KeyCode::Char('x') => {
                self.operation(Operation::Purge, self.trash.selection(false))
            }
            _ => {}
        }
    }

    fn settings_key(&mut self, key: KeyCode) {
        match (self.settings.index, key) {
            (0, KeyCode::Enter) => self.text_input(
                "并行任务数（1–16）",
                Field::Parallel,
                self.limit.to_string(),
            ),
            (0, KeyCode::Char('+' | '=')) if self.limit < 16 => self.write(Write::SetLimit {
                limit: self.limit + 1,
                revision: self.revision,
            }),
            (0, KeyCode::Char('-')) if self.limit > 1 => self.write(Write::SetLimit {
                limit: self.limit - 1,
                revision: self.revision,
            }),
            (1, KeyCode::Enter) => {
                let path = if self.download.is_empty() {
                    self.initial_local()
                } else {
                    self.download.clone()
                };
                self.picker(PickPurpose::DefaultDownload, View::Local(path));
            }
            (2, KeyCode::Enter) => self.color = !self.color,
            (3, KeyCode::Enter) => self.emoji = !self.emoji,
            _ => {}
        }
    }

    pub(super) fn help(&mut self) {
        self.dialog(
            "快捷键",
            vec![
                "1–5 切页 · ← 聚焦导航 · ↑↓ 移动 · Enter 打开 · Tab 操作栏".into(),
                "文件：/ 搜索（Tab 切换搜索范围） · e 路径 · r 刷新 · l 定位 · i 详情".into(),
                "文件：Space 勾选 · a 批量操作 · u 上传 · d 下载 · Del 回收".into(),
                "传输：f 筛选 · Space 暂停或继续当前任务 · p 控制全部".into(),
                "回收站：r 还原 · Del 永久删除 · g 刷新".into(),
                "Esc 返回或取消 · q 离开 · Ctrl+C 中断当前客户端".into(),
            ],
            vec![("关闭", Choice::Close)],
            false,
        );
    }
}
