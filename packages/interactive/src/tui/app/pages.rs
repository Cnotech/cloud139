use super::{
    App, Choice, Field, Filter, NoticeKind, Page, PickPurpose, Row, Status, View, input::movement,
    paths::cloud_parent,
};
use crate::protocol::{Action, Operation, Scope, Write};
use crossterm::event::KeyCode;

impl App {
    pub(in super::super) fn toolbar(&self) -> Vec<(KeyCode, &'static str)> {
        use KeyCode::{Backspace, Char, Delete, Enter, Esc, F};
        let mut tools = Vec::new();
        match self.page {
            Page::Files | Page::Trash => {
                let trash = self.page == Page::Trash;
                let parent = !trash && self.has_parent();
                let list = if trash { &self.trash } else { &self.files };
                let row = list.row(list.cursor.index, parent);
                if !list.checked.is_empty() && !list.stale {
                    tools.extend([(Char(' '), "Space 勾选"), (Esc, "Esc 清除选择")]);
                    if trash {
                        tools.extend([(Char('r'), "r 还原"), (Delete, "Del 永久删除")]);
                    } else {
                        tools.extend([(Char('d'), "d 下载"), (F(10), "F10 更多")]);
                    }
                    return tools;
                }
                if list.error.is_some()
                    && (list.page == 0 || list.stale || matches!(row, Some(Row::More)))
                {
                    tools.push((Enter, "Enter 重试"));
                } else if let Some(row) = row {
                    match row {
                        Row::Parent => tools.push((Enter, "Enter 上一级")),
                        Row::More => {}
                        Row::Entry(item) if !list.stale => {
                            tools.push((
                                Enter,
                                if trash {
                                    "Enter 详情"
                                } else if item.dir {
                                    "Enter 进入"
                                } else {
                                    "Enter 操作"
                                },
                            ));
                            tools.push((Char(' '), "Space 勾选"));
                        }
                        _ => {}
                    }
                }
                if list.page == 0 || list.stale {
                    if parent {
                        tools.push((Backspace, "退格 上一级"));
                    }
                    return tools;
                }
                let selected = matches!(row, Some(Row::Entry(_))) && !list.stale;
                if trash {
                    if selected {
                        tools.extend([(Char('r'), "r 还原"), (Delete, "Del 永久删除")]);
                    }
                } else {
                    tools.push((Char('/'), "/ 搜索"));
                    tools.push((Char('u'), "u 上传"));
                    if selected {
                        tools.push((Char('d'), "d 下载"));
                    } else if matches!(list.query, View::Directory(_)) {
                        tools.push((Char('n'), "n 新建文件夹"));
                    }
                }
                if self.wide || trash || tools.len() < 5 {
                    tools.push((F(5), "F5 刷新"));
                }
                if !trash && (selected || matches!(list.query, View::Directory(_))) {
                    tools.push((F(10), "F10 更多"));
                }
            }
            Page::Transfers if self.pending_tasks.is_some() => tools.push((Char('f'), "f 筛选")),
            Page::Transfers => {
                if let Some(task) = self.filtered_tasks().nth(self.transfer.index) {
                    tools.push((Enter, "Enter 详情"));
                    match task.status {
                        Status::Running | Status::Waiting => tools.push((Char(' '), "Space 暂停")),
                        Status::Paused => tools.push((Char(' '), "Space 继续")),
                        _ => {}
                    }
                }
                tools.push((Char('f'), "f 筛选"));
                if self.rule_scope.is_some()
                    || matches!(self.filter, Filter::Unknown | Filter::Hidden)
                {
                    return tools;
                }
                let active = self.active_transfers();
                if active
                    || self.totals.has_paused
                    || self.filtered_tasks().any(|t| t.status == Status::Paused)
                {
                    tools.push((
                        Char('p'),
                        match (self.filter == Filter::All, active) {
                            (true, true) => "p 全部暂停",
                            (true, false) => "p 全部继续",
                            (false, true) => "p 批量暂停",
                            (false, false) => "p 批量继续",
                        },
                    ));
                    tools.push((
                        Char('x'),
                        if self.filter == Filter::All {
                            "x 取消全部"
                        } else {
                            "x 批量取消"
                        },
                    ));
                }
                if self.totals.has_done || self.filtered_tasks().any(|t| t.status == Status::Done) {
                    tools.push((Char('c'), "c 清除已完成"));
                }
            }
            Page::Sync => {
                if !self.rules.is_empty() {
                    tools.push((Enter, "Enter 详情"));
                }
                tools.push((Char('n'), "n 新建规则"));
            }
            Page::More => tools.push((Enter, "Enter 进入")),
            Page::Shares => {
                if let Some(p) = &self.share {
                    if p.loading.is_some() || p.pending.is_some() {
                        tools.push((Esc, "Esc 取消读取"));
                        if p.loading.is_some() {
                            tools.push((Char('o'), "o 打开分享链接"));
                        }
                        return tools;
                    }
                    if !p.records.is_empty() {
                        tools.extend([(Enter, "Enter 详情"), (Char(' '), "Space 勾选")]);
                    }
                    if self.wide || p.records.is_empty() {
                        tools.push((F(5), "F5 刷新"));
                    }
                    tools.push((Char('o'), "o 打开分享链接"));
                    tools.push((
                        Esc,
                        if p.selected.is_empty() {
                            "Esc 返回"
                        } else {
                            "Esc 清除选择"
                        },
                    ));
                }
            }
            Page::Settings => {
                tools.push((
                    Enter,
                    match self.settings.index {
                        2 | 3 => "Enter 切换",
                        4 => "Enter 版本详情",
                        5 => "Enter 重新登录",
                        6 => "Enter 退出",
                        _ => "Enter 修改",
                    },
                ));
                if self.settings.index == 0 {
                    tools.extend([(Char('+'), "+ 增加"), (Char('-'), "- 减少")]);
                }
            }
        }
        tools
    }

    fn active_transfers(&self) -> bool {
        self.totals.has_active
            || self
                .filtered_tasks()
                .any(|t| matches!(t.status, Status::Running | Status::Waiting))
    }

    pub(super) fn set_page(&mut self, page: Page) {
        if self.page != page {
            // 同一帧内的连续输入只能命中导航或全局快捷键，不能对新页面使用旧列表坐标。
            use super::Hit;
            self.hits.retain(|(_, hit)| match hit {
                Hit::Nav(_) | Hit::NavArea => true,
                Hit::Key(key) => super::input::global_key(*key),
                _ => false,
            });
            self.last_click = None;
        }
        if self.page == Page::Transfers && self.rule_scope.is_some() {
            self.clear_transfer_filter();
        }
        self.sorting = None;
        self.page = page;
        if page != Page::Shares {
            self.share = None;
        } else if self.share.is_none() {
            self.start_share(Vec::new(), super::share::Mode::Sent);
        }
        self.tools = None;
        if page == Page::Trash && self.trash.page == 0 {
            self.browse(self.trash.id, 1);
        }
    }

    pub(super) fn page_key(&mut self, key: KeyCode) {
        if !self.ready() {
            return;
        }
        if key == KeyCode::Esc {
            return self.page_escape();
        }
        if let Some(delta) = movement(key) {
            let count = match self.page {
                Page::Files => self.files.count(self.has_parent()),
                Page::Transfers => self.filtered_tasks().count(),
                Page::Sync => self.rules.len(),
                Page::Trash => self.trash.count(false),
                Page::More => return,
                Page::Shares => return self.sent_key(key),
                Page::Settings => 7,
            };
            if self.page == Page::Transfers {
                if self.pending_tasks.is_none() {
                    self.transfer.shift(delta, count);
                    let page = self.totals.query.page;
                    if delta > 0 && self.totals.more && self.transfer.index + 6 >= count {
                        self.task_page(page + 1);
                    } else if delta < 0 && page > 0 && self.transfer.index < 6 {
                        self.task_page(page - 1);
                    }
                }
                return;
            }
            let next = match self.page {
                Page::Files => self.files.advance(delta, self.has_parent()),
                Page::Trash => self.trash.advance(delta, false),
                _ => {
                    self.page_cursor().shift(delta, count);
                    None
                }
            };
            if let Some((id, page)) = next {
                self.browse(id, page);
            }
            return;
        }
        match self.page {
            Page::Files => self.files_key(key),
            Page::Transfers => self.transfer_key(key),
            Page::Sync => self.sync_key(key),
            Page::Trash => self.trash_key(key),
            Page::More if key == KeyCode::Enter => self.set_page(Page::Shares),
            Page::More => {}
            Page::Shares => self.sent_key(key),
            Page::Settings => self.settings_key(key),
        }
    }

    fn has_transfer_filter(&self) -> bool {
        self.filter != Filter::All || self.rule_scope.is_some()
    }

    fn clear_transfer_filter(&mut self) {
        self.rule_scope = None;
        self.filter = Filter::All;
        self.task_page(0);
    }

    fn page_escape(&mut self) {
        match self.page {
            Page::Files if !self.files.checked.is_empty() => self.files.clear_selection(),
            Page::Files if self.has_parent() || self.sorting.is_some() => self.up_files(),
            Page::Transfers if self.has_transfer_filter() => self.clear_transfer_filter(),
            Page::Trash if !self.trash.checked.is_empty() => self.trash.clear_selection(),
            Page::Shares => self.sent_key(KeyCode::Esc),
            _ => self.notify(NoticeKind::Hint, "按 q 退出"),
        }
    }

    pub(super) fn page_cursor(&mut self) -> &mut super::Cursor {
        match self.page {
            Page::Files => &mut self.files.cursor,
            Page::Transfers => &mut self.transfer,
            Page::Sync => &mut self.sync,
            Page::Trash => &mut self.trash.cursor,
            Page::More => unreachable!("更多只有一个操作入口"),
            Page::Shares => &mut self.share.as_mut().expect("分享管理已初始化").sent,
            Page::Settings => &mut self.settings,
        }
    }

    fn files_key(&mut self, key: KeyCode) {
        let parent = self.has_parent();
        match key {
            KeyCode::Enter
                if (self.files.stale || self.files.page == 0) && self.files.pending.is_some() => {}
            KeyCode::Enter if self.files.stale && self.files.error.is_some() => {
                self.retry_refresh()
            }
            KeyCode::Enter if self.files.page == 0 && self.files.error.is_some() => {
                self.browse(self.files.id, 1)
            }
            KeyCode::Enter => match self.files.row(self.files.cursor.index, parent) {
                Some(Row::Parent) => self.up_files(),
                Some(Row::More) => self.browse(self.files.id, self.files.page + 1),
                Some(Row::Entry(item)) if item.dir => {
                    let item = item.clone();
                    let id = self.next_id();
                    self.open_listing(self.files.child(id, &item))
                }
                Some(Row::Entry(item)) if !self.files.stale => {
                    self.file_menu(vec![item.clone()], false)
                }
                None if self.files.error.is_some() => {
                    self.browse(self.files.id, self.files.page + 1)
                }
                _ => {}
            },
            KeyCode::Backspace => self.up_files(),
            KeyCode::Char(' ') => self.files.toggle(parent),
            KeyCode::Char('e') => self.text_input("跳转到云端目录", Field::Path, String::new()),
            KeyCode::Char('/') => {
                self.text_input("搜索关键词", Field::Search { scoped: false }, String::new())
            }
            KeyCode::Char('r') | KeyCode::F(5) => self.manual_refresh(),
            KeyCode::Char('u') => {
                self.picker(PickPurpose::Source, View::Local(self.initial_local()))
            }
            KeyCode::Char('n') if matches!(self.files.query, View::Directory(_)) => {
                self.operation(Operation::Mkdir, Vec::new())
            }
            KeyCode::Char('d') => self.operation(Operation::Download, self.files.selection(parent)),
            KeyCode::F(2) if self.files.checked.len() > 1 => {
                self.notify(super::NoticeKind::Warning, "重命名只支持一个条目")
            }
            KeyCode::F(2) => self.operation(Operation::Rename, self.files.selection(parent)),
            KeyCode::Char('c') => self.operation(Operation::Copy, self.files.selection(parent)),
            KeyCode::Char('m' | 'M' | 'v') => {
                self.operation(Operation::Move, self.files.selection(parent))
            }
            KeyCode::Delete => self.operation(Operation::Remove, self.files.selection(parent)),
            KeyCode::Char('s') => self.sort_menu(),
            KeyCode::Char('a') => self.file_menu(self.files.selection(parent), false),
            KeyCode::Char('o') => self.start_share(vec![], super::share::Mode::Input),
            KeyCode::F(10) => self.file_menu(self.files.selection(parent), true),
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
        if self.pending_tasks.is_some() && key != KeyCode::Char('f') {
            return;
        }
        if matches!(key, KeyCode::Char('p' | 'x' | 'c'))
            && !self.toolbar().iter().any(|(code, _)| *code == key)
        {
            return;
        }
        let scope = if self.filter == Filter::All {
            Scope::All
        } else {
            Scope::Filtered(self.filter)
        };
        let task = self.filtered_tasks().nth(self.transfer.index).cloned();
        match key {
            KeyCode::Enter => {
                if let Some(task) = task {
                    self.task_info(task);
                }
            }
            KeyCode::Char('f') => {
                self.filter = if self.rule_scope.is_some() {
                    match self.filter {
                        Filter::All => Filter::Unknown,
                        Filter::Unknown => Filter::Done,
                        Filter::Done => Filter::Hidden,
                        _ => Filter::All,
                    }
                } else {
                    self.filter.next()
                };
                self.task_page(0);
            }
            KeyCode::Char('p') => {
                let action = if self.active_transfers() {
                    Action::Pause
                } else {
                    Action::Resume
                };
                self.write(Write::Control {
                    scope,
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
            KeyCode::Char('x') => {
                let range = if self.filter == Filter::All {
                    "整个队列"
                } else {
                    self.filter.label()
                };
                self.confirm_control(
                    "取消传输",
                    format!("取消「{range}」中所有尚未结束的传输。服务会核查已提交的步骤。"),
                    scope,
                    Action::Cancel,
                    self.revision,
                )
            }
            KeyCode::Char('c') => {
                let message = if matches!(self.filter, Filter::All | Filter::Done) {
                    "清除所有已完成的记录，保留文件与未确认任务。".into()
                } else {
                    format!(
                        "清除「{}」中所有已完成的记录，保留文件与未确认任务。",
                        self.filter.label()
                    )
                };
                self.confirm_control(
                    "清除已完成记录",
                    message,
                    scope,
                    Action::Clear,
                    self.revision,
                )
            }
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
                    (
                        if self.local {
                            "本机 → 云端"
                        } else {
                            "服务主机 → 云端"
                        },
                        Choice::NewRule(true),
                    ),
                    (
                        if self.local {
                            "云端 → 本机"
                        } else {
                            "云端 → 服务主机"
                        },
                        Choice::NewRule(false),
                    ),
                ],
                false,
            ),
            _ => {}
        }
    }

    fn trash_key(&mut self, key: KeyCode) {
        match key {
            KeyCode::Enter if self.trash.stale && self.trash.error.is_some() => {
                self.retry_refresh()
            }
            KeyCode::Enter if self.trash.stale => {}
            KeyCode::Enter => match self.trash.row(self.trash.cursor.index, false) {
                Some(Row::Entry(item)) if !self.trash.stale => self.file_info(item.clone(), true),
                Some(Row::More) => self.browse(self.trash.id, self.trash.page + 1),
                None if self.trash.error.is_some() => {
                    self.browse(self.trash.id, self.trash.page + 1)
                }
                _ => {}
            },
            KeyCode::Char(' ') => self.trash.toggle(false),
            KeyCode::Char('g') | KeyCode::F(5) => self.manual_refresh(),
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
            (1, KeyCode::Enter) => self.picker(
                PickPurpose::DefaultDownload,
                View::Local(self.download_dir().to_owned()),
            ),
            (2, KeyCode::Enter) => self.color = !self.color,
            (3, KeyCode::Enter) => self.emoji = !self.emoji,
            (4, KeyCode::Enter) => self.dialog(
                "版本更新",
                super::Content::Version,
                vec![("关闭", Choice::Close)],
                false,
            ),
            (5, KeyCode::Enter) => self.open_login(),
            (6, KeyCode::Enter) => self.request_exit(),
            _ => {}
        }
    }

    pub(super) fn help(&mut self) {
        let title = if self.ready() && !self.nav {
            format!("快捷键 · {}", self.page.title())
        } else {
            "快捷键".into()
        };
        let mut rows = self.help_rows();
        if self.ready() {
            rows.push(("F8", "查看后台操作"));
        }
        self.dialog(
            title,
            super::Content::Help(rows),
            vec![("关闭", Choice::Close)],
            false,
        );
    }

    fn help_rows(&self) -> Vec<(&'static str, &'static str)> {
        if !self.ready() {
            let mut rows = vec![("q", "退出")];
            if self.connected && !matches!(self.account, super::Account::Invalid(_)) {
                rows.push(("r", "刷新二维码"));
                rows.push(("F8", "Token 登录"));
                if matches!(self.dialogs.last(), Some(super::Dialog::Login(_))) {
                    rows.push(("Esc", "取消扫码"));
                }
            }
            return rows;
        }
        if self.nav {
            return vec![("↑ ↓ / 1–6", "切换页面"), ("Enter", "进入当前页面")];
        }
        if self.tools.is_some() {
            return vec![
                ("← →", "选择操作"),
                ("Enter", "执行选中操作"),
                ("Tab", "返回列表"),
            ];
        }

        // 操作栏和菜单已标明具体按键，这里只补充导航和容易遗漏的用法。
        let mut rows = vec![
            ("1–6", "切换页面，5 更多，6 设置"),
            ("← / →", "打开导航 / 返回内容区"),
        ];
        if self.page != Page::More {
            rows.push(("↑ ↓ / PgUp PgDn", "逐项移动 / 每次移动 10 项"));
        }
        rows.push(("Tab", "进入操作栏，← → 选择，Enter 执行"));
        match self.page {
            Page::Files => {
                rows.push(("Space", "勾选多项后按 F10 批量操作"));
                rows.push(("F10 → g / o", "创建分享链接 / 打开分享链接"));
                if !self.files.checked.is_empty() {
                    rows.push(("Esc", "清除选择"));
                } else if self.has_parent() {
                    rows.push(("Esc", "上一步"));
                }
                if self.has_parent() {
                    rows.push(("退格", "返回上级目录或上一视图"));
                }
                if matches!(self.files.query, View::Search { .. }) {
                    rows.push(("l", "打开搜索结果所在目录"));
                } else {
                    rows.push(("e", "输入路径跳转到云端目录"));
                    if self.can_sort() {
                        rows.push(("s", "排序方式，点击列头切换升降序"));
                    }
                }
            }
            Page::Transfers if self.has_transfer_filter() => {
                rows.push(("Esc", "清除筛选，查看全部任务"));
            }
            Page::Shares => rows.extend([
                ("Space", "勾选分享"),
                ("Del", "删除分享，优先处理勾选项"),
                ("Enter / o", "查看详情 / 打开分享链接"),
                ("F5", "刷新发出的分享"),
            ]),
            Page::Trash => rows.push(("Space", "勾选多项，按 Esc 清除选择")),
            Page::More => rows.push(("Enter", "进入分享管理")),
            Page::Transfers | Page::Sync | Page::Settings => {}
        }
        if (self.page == Page::Files && self.files.more)
            || (self.page == Page::Trash && self.trash.more)
        {
            rows.push(("End", "滚动到末尾自动加载"));
        }
        rows
    }
}
