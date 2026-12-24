use crate::{
    app::{App, Modal, PAGES, PARALLEL_TASKS, Zone},
    model::{Item, Job, View},
};
use crossterm::event::KeyCode;

impl Modal {
    // 操作提示和按键分发共用这张表。提交用功能键，避免占用输入字符。
    pub fn binding(&self, index: usize) -> (KeyCode, &'static str) {
        use KeyCode::*;
        if self.title == "菜单" {
            return (
                Char((b'1' + index as u8) as char),
                ["1", "2", "3", "4", "5"][index],
            );
        }
        match self.buttons[index] {
            "取消" | "关闭" | "返回" => (Esc, "Esc"),
            "暂停任务" | "继续任务" | "暂停规则" | "启用规则" => (Char('p'), "p"),
            "还原" => (Char('r'), "r"),
            "移除任务" | "移入回收站" | "永久删除" => (Delete, "Del"),
            "查看详情" => (Char('i'), "i"),
            "下载" => (Char('d'), "d"),
            "重命名" => (F(2), "F2"),
            "复制" => (Char('c'), "c"),
            "移动" => (Char('m'), "m"),
            "新建目录" => (Char('n'), "n"),
            "打开所在目录" => (Char('o'), "o"),
            "手动输入路径" => (Char('e'), "e"),
            "更改目标" => (Char('t'), "t"),
            "下一步" => (Char('u'), "u"),
            "返回选择" => (Backspace, "退格"),
            _ => (F(9), "F9"),
        }
    }
}

impl App {
    pub fn confirm_action(
        &mut self,
        title: &'static str,
        description: String,
        action: &'static str,
    ) {
        self.modal = Some(Modal::new(title, vec![description], vec!["取消", action]));
    }

    pub fn confirm_remove(&mut self) {
        if let Some(i) = self.current_job() {
            self.confirm_action("移除任务", self.jobs[i].name.clone(), "移除");
        }
    }

    pub fn task_details(&mut self) {
        if let Some(i) = self.current_job() {
            let job = &self.jobs[i];
            let mut actions = vec!["关闭"];
            if job.progress < 1000 {
                actions.push(if job.paused {
                    "继续任务"
                } else {
                    "暂停任务"
                });
            }
            actions.push("移除任务");
            self.modal = Some(Modal::new("任务详情", vec![], actions));
        }
    }

    pub fn rule_details(&mut self) {
        let rule = &self.rules[self.cursor - usize::from(self.conflict)];
        self.modal = Some(Modal::new(
            "同步规则",
            vec![],
            vec![
                "关闭",
                if rule.enabled {
                    "暂停规则"
                } else {
                    "启用规则"
                },
            ],
        ));
    }

    pub fn trash_details(&mut self) {
        if !self.drive.trash.is_empty() {
            self.modal = Some(Modal::new(
                "回收站详情",
                vec![],
                vec!["关闭", "还原", "永久删除"],
            ));
        }
    }

    pub fn file_menu(&mut self, item: Item) {
        let mut actions = vec!["查看详情", "下载", "重命名", "复制", "移动", "移入回收站"];
        if !self.drive.view.query.is_empty() {
            actions.insert(1, "打开所在目录");
        }
        let mut menu = Modal::new("文件操作", vec![item.name().into()], actions);
        // 直接打开文件时锁定光标所在项，保留列表中已有的批量勾选。
        menu.targets.push(item);
        self.modal = Some(menu);
    }

    fn download(&mut self, targets: Vec<Item>) {
        let mut modal = self.destination("↓ 下载到本地", &self.download_dir);
        modal.targets = targets;
        self.modal = Some(modal);
    }

    pub fn input(&mut self, title: &'static str, text: String, lines: Vec<String>) {
        let confirm = match title {
            "搜索文件" => "搜索",
            "新建目录" => "创建",
            _ => "保存",
        };
        let mut modal = Modal::new(title, lines, vec!["取消", confirm]);
        modal.input = Some(text);
        modal.choice = 1;
        self.modal = Some(modal);
    }

    pub fn shortcut(&mut self, key: KeyCode) {
        use KeyCode::*;
        self.zone = Zone::Main;
        self.message.clear();
        self.modal = Some(match key {
            Char('m') => {
                let mut menu = Modal::new("菜单", vec![], PAGES.to_vec());
                menu.choice = self.page;
                menu
            }
            Char('?') => Modal::new(
                "快捷键",
                [
                    "↑ ↓ / PgUp PgDn   导航切页，列表移动或翻屏",
                    "← / →             聚焦导航或右侧内容",
                    "Enter / 双击      进入目录或打开文件操作",
                    "上一级 / 退格     返回上级目录或上一视图",
                    "空格 / Shift+↓    勾选或连续选择",
                    "End → Enter       到末尾并加载更多",
                    "/  F5  F10        搜索、刷新、更多",
                    "u / d             文件页上传、下载",
                    "空格 / p / c      暂停单项、全部暂停、清除已完成",
                    "! / r             处理冲突或扫描规则",
                    "r / Del / c       回收站还原、永久删除、清空",
                    "Tab / Shift+Tab   切换区域",
                    "m / 1–5           菜单或切换页面",
                    "Esc / q           返回或退出",
                    "弹窗 Tab / Enter  切换操作、执行选中项",
                    "Esc / F9          关闭弹窗、提交标有 F9 的操作",
                ]
                .map(String::from)
                .to_vec(),
                vec!["关闭"],
            ),
            Char('q') => Modal::new(
                "离开界面",
                vec!["退出后将结束本次模拟会话。".into()],
                vec!["取消", "退出"],
            ),
            Char('!') if self.conflict => {
                self.resolution = 0;
                let mut m = Modal::new("处理同步冲突", vec![], vec!["取消", "确认"]);
                m.choice = 1;
                m
            }
            Char('p') if self.page == 1 => {
                let pause = self.jobs.iter().any(Job::active);
                for job in self.jobs.iter_mut().filter(|j| j.progress < 1000) {
                    job.paused = pause;
                }
                self.cursor = 0;
                return;
            }
            Char('r') | Delete | Char('c') if self.page == 3 => {
                let title = match key {
                    Char('r') => "还原",
                    Delete => "永久删除",
                    _ => "清空回收站",
                };
                return self.confirm_trash(title, None);
            }
            Char('r') if self.page == 2 => {
                self.message = "扫描完成".into();
                return;
            }
            Char('c') if self.page == 1 => {
                let count = self.jobs.iter().filter(|j| j.progress == 1000).count();
                if count > 0 {
                    self.confirm_action(
                        "清除已完成记录",
                        format!("仅清除 {count} 条记录，保留已传输的文件。"),
                        "清除",
                    );
                }
                return;
            }
            Char('u') if self.page == 0 => Modal::upload_picker(self.drive.view.display_dir()),
            _ if self.page != 0 => return,
            Char('/') => {
                self.input(
                    "搜索文件",
                    self.drive.view.query.clone(),
                    vec!["按名称搜索个人云".into()],
                );
                return;
            }
            F(5) => {
                self.drive.refresh();
                self.message = "已刷新当前列表".into();
                return;
            }
            F(10) => {
                let targets = self.drive.targets();
                let mut menu = vec!["新建目录"];
                if targets.len() == 1 {
                    if !self.drive.view.query.is_empty() {
                        menu.push("打开所在目录");
                    }
                    menu.extend(["查看详情", "重命名"]);
                }
                if !targets.is_empty() {
                    menu.extend(["下载", "复制", "移动", "移入回收站"]);
                }
                let mut modal = Modal::new("更多操作", vec![], menu);
                modal.targets = targets;
                modal
            }
            Char('d') => {
                let targets = self.drive.targets();
                if targets.is_empty() {
                    self.message = "请先选择要下载的条目".into();
                } else {
                    self.download(targets);
                }
                return;
            }
            _ => return,
        });
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(modal) = &mut self.modal
            && let Some(value) = &mut modal.input
        {
            let left = 128usize.saturating_sub(value.chars().count());
            value.extend(text.chars().filter(|ch| !ch.is_control()).take(left));
        }
    }

    pub fn modal_key(&mut self, key: KeyCode) {
        use KeyCode::*;
        let Some(modal) = &mut self.modal else { return };
        modal.error.clear();
        let len = modal.buttons.len();
        if key == Esc {
            self.modal = modal.previous.take().map(|m| *m);
            return;
        }
        if modal.input.is_some()
            && let Char(ch) = key
        {
            if !ch.is_control() {
                self.paste(&ch.to_string());
            }
            return;
        }
        if let Some(index) = (0..len).find(|&i| modal.binding(i).0 == key) {
            return self.choose(index);
        }
        if modal.directory.is_some() {
            return self.directory_key(key);
        }
        if modal.upload.is_some() {
            return self.upload_key(key);
        }
        match key {
            Up | Down | Char('1'..='3') if modal.title == "处理同步冲突" => {
                self.resolution = match key {
                    Char(c) => (c as u8 - b'1') as usize,
                    _ => (self.resolution + if key == Down { 1 } else { 2 }) % 3,
                };
                modal.choice = usize::from(self.resolution != 1);
            }
            Enter | Right if key == Enter || modal.title == "菜单" => {
                let choice = modal.choice;
                self.choose(choice);
            }
            Left | Up | BackTab => modal.choice = (modal.choice + len - 1) % len,
            Right | Down | Tab => modal.choice = (modal.choice + 1) % len,
            Backspace => {
                if let Some(value) = &mut modal.input {
                    value.pop();
                }
            }
            _ => {}
        }
    }

    pub fn choose(&mut self, index: usize) {
        let Some(mut modal) = self.modal.take() else {
            return;
        };
        let action = modal.buttons[index];
        match action {
            "取消" | "关闭" | "返回" => {
                self.modal = modal.previous.map(|m| *m);
                return;
            }
            "手动输入路径" => return self.edit_path(modal),
            "定位" => return self.locate_path(modal),
            "更改目标" => {
                let mut picker =
                    self.destination("选择上传目录", &modal.upload.as_ref().unwrap().dest);
                picker.previous = Some(Box::new(modal));
                self.modal = Some(picker);
                return;
            }
            "选用此目录" => {
                let mut previous = modal.previous.unwrap();
                let u = previous.upload.as_mut().unwrap();
                let path = modal.directory.unwrap().path;
                if u.dest != path {
                    u.dest = path;
                    previous.error.clear();
                    if u.reviewing() {
                        u.prepare(&self.drive, &self.jobs);
                        previous.choice = 2;
                    }
                }
                self.modal = Some(*previous);
                return;
            }
            _ => {}
        }
        if modal.upload.is_some() {
            return self.upload_action(modal, action);
        }
        let value = modal
            .directory
            .as_ref()
            .map(|d| d.path.as_str())
            .or(modal.input.as_deref())
            .unwrap_or("")
            .trim();
        let targets = &modal.targets;
        match modal.title {
            "菜单" => self.open(index),
            "回收站详情" => return self.confirm_trash(action, Some(modal)),
            "还原" | "永久删除" | "清空回收站" => return self.apply_trash(modal),
            "任务详情" => {
                if action == "移除任务" {
                    self.confirm_remove();
                } else if let Some(i) = self.current_job() {
                    self.pause(i);
                }
            }
            "移除任务" => {
                if let Some(i) = self.current_job() {
                    self.jobs.remove(i);
                }
                self.cursor = self.cursor.min(self.jobs.len().saturating_sub(1));
            }
            "清除已完成记录" => {
                self.jobs.retain(|j| j.progress < 1000);
                self.cursor = self.cursor.min(self.jobs.len().saturating_sub(1));
            }
            "同步规则" => {
                let rule = &mut self.rules[self.cursor - usize::from(self.conflict)];
                rule.enabled = !rule.enabled;
            }
            "重置模拟数据" => {
                *self = Self::new();
                self.open(1);
            }
            "下载目录" => {
                if value.is_empty() {
                    modal.error = "请输入下载目录".into();
                } else {
                    self.download_dir = value.into();
                }
            }
            "查看详情" => {
                self.download(modal.targets);
                return;
            }
            "更多操作" | "文件操作" => {
                let first = targets.first();
                match action {
                    "新建目录" => self.input(
                        action,
                        String::new(),
                        vec![self.drive.view.display_dir().into()],
                    ),
                    "打开所在目录" => {
                        let item = &targets[0];
                        self.drive.go(View::new(item.parent()));
                        self.drive.focus_path(&item.path);
                    }
                    "下载" => {
                        self.download(modal.targets);
                        return;
                    }
                    "查看详情" => {
                        if let Some(item) = first {
                            self.modal = Some(Modal::new(
                                action,
                                vec![
                                    item.path.clone(),
                                    format!("大小  {}", item.size),
                                    format!("修改  {} (UTC+8)", item.date),
                                ],
                                vec!["关闭", "下载"],
                            ));
                        }
                    }
                    "重命名" => self.input(
                        action,
                        targets[0].name().into(),
                        vec![targets[0].path.clone()],
                    ),
                    "移动" | "复制" => self.modal = Some(self.destination(action, "/")),
                    "移入回收站" => {
                        self.modal = Some(Modal::new(
                            action,
                            vec![
                                format!("已选 {} 项，包含全部子目录和文件", targets.len()),
                                targets[0].path.clone(),
                            ],
                            vec!["取消", "确认移入"],
                        ))
                    }
                    _ => {}
                }
                if let Some(next) = &mut self.modal {
                    next.targets = std::mem::take(&mut modal.targets);
                }
            }
            "搜索文件" => {
                if value.is_empty() {
                    modal.error = "请输入搜索关键词".into();
                } else {
                    let mut view = View::new(&self.drive.view.dir);
                    view.query = value.into();
                    self.drive.go(view);
                }
            }
            PARALLEL_TASKS => match value.parse::<u16>() {
                Ok(n @ 1..=16) => self.limit = n,
                _ => modal.error = "请输入 1 至 16 的整数".into(),
            },
            "离开界面" => self.quit = true,
            "↓ 下载到本地" => {
                if value.is_empty() {
                    modal.error = "请输入保存目录".into();
                } else {
                    for item in targets {
                        self.jobs
                            .push(Job::new(item.name(), &item.size, value, false, 0));
                    }
                    self.message = format!("已加入下载队列 · {} 项", targets.len());
                }
            }
            "处理同步冲突" => {
                let action = ["保留两份", "使用本地版本", "跳过本次"][self.resolution];
                if action == "保留两份" {
                    self.drive
                        .insert(Item::new("/项目/预算表 (本地).xlsx", "48 KB"));
                }
                if action == "使用本地版本"
                    && let Some(item) = self
                        .drive
                        .files
                        .iter_mut()
                        .find(|i| i.path == "/项目/预算表.xlsx")
                {
                    item.size = "48 KB".into();
                }
                self.conflict = self.resolution == 2;
                self.cursor = 0;
                self.message = format!("已处理冲突 · {action}");
            }
            _ => match self.drive.change(modal.title, value, targets) {
                Ok(()) => self.message = format!("{}完成", modal.title),
                Err(e) => modal.error = e.into(),
            },
        }
        if !modal.error.is_empty() {
            self.modal = Some(modal);
        }
    }
}
