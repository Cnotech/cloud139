use crate::model::{Drive, Item, Job, Row, Rule, View};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

pub const PAGES: [&str; 5] = ["我的文件", "传输", "同步", "回收站", "设置"];
pub const PARALLEL_TASKS: &str = "并行任务数";
const FILE_TOOLS: [(&str, KeyCode); 5] = [
    ("/ 搜索", KeyCode::Char('/')),
    ("u 上传", KeyCode::Char('u')),
    ("d 下载", KeyCode::Char('d')),
    ("F5 刷新", KeyCode::F(5)),
    ("F10 更多", KeyCode::F(10)),
];
const PAUSE_ALL: (&str, KeyCode) = ("p 全部暂停", KeyCode::Char('p'));
const RESUME_ALL: (&str, KeyCode) = ("p 全部继续", KeyCode::Char('p'));
const CLEAR_DONE: (&str, KeyCode) = ("c 清除已完成", KeyCode::Char('c'));

#[derive(Clone, Copy, PartialEq)]
pub enum Zone {
    Main,
    Nav,
    Tools,
}

#[derive(Clone, Copy)]
pub enum Target {
    Key(KeyCode),
    Navigation(Option<usize>),
    Page(usize),
    Row(usize),
    Check(usize),
    Button(usize),
    DirectoryRow(usize),
    UploadRow(usize),
    UploadCheck(usize),
    Root,
    Pause(usize),
    ToggleRule(usize),
    Conflict(usize),
}

pub struct Modal {
    pub title: &'static str,
    pub lines: Vec<String>,
    pub input: Option<String>,
    pub buttons: Vec<&'static str>,
    pub choice: usize,
    pub error: String,
    pub targets: Vec<Item>,
    pub trash_ids: Vec<usize>,
    pub previous: Option<Box<Modal>>,
    pub directory: Option<Box<crate::directory::Directory>>,
    pub upload: Option<Box<crate::upload::Upload>>,
}

impl Modal {
    pub fn new(title: &'static str, lines: Vec<String>, buttons: Vec<&'static str>) -> Self {
        Self {
            title,
            lines,
            buttons,
            input: None,
            choice: 0,
            error: String::new(),
            targets: vec![],
            trash_ids: vec![],
            previous: None,
            directory: None,
            upload: None,
        }
    }
}

pub struct App {
    pub endpoint: SocketAddr,
    pub drive: Drive,
    pub jobs: Vec<Job>,
    pub page: usize,
    pub zone: Zone,
    pub cursor: usize,
    pub toolbar: usize,
    pub hits: Vec<(Rect, Target)>,
    pub height: usize,
    pub wide: bool,
    pub modal: Option<Modal>,
    pub message: String,
    pub quit: bool,
    pub conflict: bool,
    pub rules: [Rule; 3],
    pub download_dir: String,
    pub resolution: usize,
    pub limit: u16,
    pub plain: bool,
    pub alerts: bool,
    pub emoji: bool,
    last_click: Option<(Instant, usize)>,
}

impl App {
    pub fn new() -> Self {
        let enabled = |key| std::env::var_os(key).is_some_and(|v| !v.is_empty());
        Self {
            // 浏览器预览由桥接服务传入地址，独立启动时使用示例地址。
            endpoint: std::env::var("CLOUD139_PREVIEW_ADDR")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 13980))),
            drive: Drive::new(),
            jobs: Job::samples(),
            page: 0,
            zone: Zone::Main,
            cursor: 0,
            toolbar: 0,
            hits: vec![],
            height: 1,
            wide: true,
            modal: None,
            message: String::new(),
            quit: false,
            conflict: true,
            rules: Rule::samples(),
            // 同机下载从终端启动目录开始，云端导航不会改变保存位置。
            download_dir: std::env::current_dir()
                .map(|dir| dir.display().to_string())
                .unwrap_or_else(|_| ".".into()),
            resolution: 0,
            limit: 5,
            plain: enabled("NO_COLOR"),
            alerts: !enabled("NO_COLOR"),
            emoji: !enabled("NO_EMOJI"),
            last_click: None,
        }
    }

    // 工具栏绘制和键盘导航只使用当前可执行的操作。
    pub fn tools(&self) -> &'static [(&'static str, KeyCode)] {
        match self.page {
            0 => &FILE_TOOLS,
            1 => {
                let active = self.jobs.iter().any(Job::active);
                let pending = active || self.jobs.iter().any(|j| j.progress < 1000);
                let done = self.jobs.iter().any(|j| j.progress == 1000);
                match (pending, done) {
                    (true, true) if active => &[PAUSE_ALL, CLEAR_DONE],
                    (true, true) => &[RESUME_ALL, CLEAR_DONE],
                    (true, false) if active => &[PAUSE_ALL],
                    (true, false) => &[RESUME_ALL],
                    (false, true) => &[CLEAR_DONE],
                    (false, false) => &[],
                }
            }
            3 if !self.drive.trash.is_empty() => {
                const ACTIONS: [(&str, KeyCode); 3] = [
                    ("r 还原", KeyCode::Char('r')),
                    ("Del 永久删除", KeyCode::Delete),
                    ("c 清空回收站", KeyCode::Char('c')),
                ];
                if self.drive.trash.iter().any(|entry| entry.checked) {
                    &ACTIONS[..2]
                } else {
                    &ACTIONS
                }
            }
            _ => &[],
        }
    }

    // 列表按显示顺序移动焦点，任务本身保持插入顺序。
    pub fn job_order(&self) -> Vec<usize> {
        let mut order: Vec<_> = (0..self.jobs.len()).collect();
        order.sort_by_key(|&i| (self.jobs[i].progress == 1000, self.jobs[i].paused));
        order
    }

    pub fn current_job(&self) -> Option<usize> {
        self.job_order().get(self.cursor).copied()
    }

    pub fn pause(&mut self, index: usize) {
        if let Some(job) = self.jobs.get_mut(index)
            && job.progress < 1000
        {
            job.paused = !job.paused;
            self.cursor = self
                .job_order()
                .iter()
                .position(|&i| i == index)
                .unwrap_or_default();
        }
    }

    pub fn open(&mut self, index: usize) {
        self.switch_page(index, Zone::Main);
    }

    fn switch_page(&mut self, index: usize, focus: Zone) {
        if self.page != index {
            self.cursor = 0;
            self.toolbar = 0;
        }
        self.page = index;
        self.zone = focus;
        self.message.clear();
    }

    pub fn ensure_visible(&mut self) {
        let count = self.drive.row_count();
        let view = &mut self.drive.view;
        view.top = view
            .top
            .min(count.saturating_sub(self.height))
            .min(view.focus);
        if view.focus >= view.top + self.height {
            view.top = view.focus + 1 - self.height;
        }
    }

    fn step(&mut self, delta: isize, extend: bool) {
        let clamp = |index: usize, len: usize| {
            index
                .saturating_add_signed(delta)
                .min(len.saturating_sub(1))
        };
        match self.zone {
            Zone::Nav => self.switch_page(clamp(self.page, PAGES.len()), Zone::Nav),
            Zone::Tools => self.toolbar = clamp(self.toolbar, self.tools().len()),
            Zone::Main if self.page == 0 => {
                let old = self.drive.view.focus;
                let index = clamp(old, self.drive.row_count());
                if extend {
                    for i in old.min(index)..=old.max(index) {
                        if let Some(Row::Item(file)) = self.drive.row(i) {
                            self.drive
                                .selected
                                .insert(self.drive.files[file].path.clone());
                        }
                    }
                }
                self.drive.view.focus = index;
            }
            Zone::Main => {
                let len = match self.page {
                    1 => self.jobs.len(),
                    2 => self.rules.len() + usize::from(self.conflict),
                    3 => self.drive.trash.len(),
                    _ => 6,
                };
                self.cursor = clamp(self.cursor, len);
            }
        }
    }

    fn focus_nav(&mut self) {
        if self.wide {
            self.zone = Zone::Nav;
        } else {
            self.shortcut(KeyCode::Char('m'));
        }
    }

    fn enter_row(&mut self) {
        match self.drive.row(self.drive.view.focus) {
            Some(Row::Parent) => self.drive.up(),
            Some(Row::More) => self.drive.view.loaded += 100,
            Some(Row::Item(i)) => {
                let item = &self.drive.files[i];
                if item.folder() {
                    let mut view = View::new(&item.path);
                    view.focus = view.first_item();
                    self.drive.go(view);
                } else {
                    self.file_menu(item.clone());
                }
            }
            None => {}
        }
    }

    fn activate(&mut self) {
        match self.zone {
            Zone::Nav => self.zone = Zone::Main,
            Zone::Tools => {
                self.zone = Zone::Main;
                if let Some(&(_, key)) = self.tools().get(self.toolbar) {
                    self.shortcut(key);
                }
            }
            Zone::Main => match self.page {
                0 => self.enter_row(),
                1 => self.task_details(),
                2 if self.cursor == 0 && self.conflict => self.shortcut(KeyCode::Char('!')),
                2 => self.rule_details(),
                3 => self.trash_details(),
                4 => match self.cursor {
                    0 => self.input(
                        PARALLEL_TASKS,
                        self.limit.to_string(),
                        vec!["上传、下载和同步合计，按文件计数（1–16）".into()],
                    ),
                    1 => self.input(
                        "下载目录",
                        self.download_dir.clone(),
                        vec!["默认保存目录".into()],
                    ),
                    2 => self.emoji = !self.emoji,
                    3 => {
                        self.plain = false;
                        self.alerts = !self.alerts;
                    }
                    4 => self.confirm_action(
                        "重置模拟数据",
                        "本次对示例文件、任务和设置的更改将被清除。".into(),
                        "重置",
                    ),
                    _ => self.shortcut(KeyCode::Char('q')),
                },
                _ => {}
            },
        }
    }

    pub fn key(&mut self, key: KeyEvent) {
        use KeyCode::*;
        self.last_click = None;
        if self.modal.is_some() {
            self.modal_key(key.code);
            return;
        }
        self.message.clear();
        match key.code {
            Tab | BackTab if !self.wide && self.zone == Zone::Nav => self.zone = Zone::Main,
            Tab | BackTab => {
                let zones = match (self.wide, !self.tools().is_empty()) {
                    (true, true) if matches!(self.page, 1 | 3) => {
                        vec![Zone::Main, Zone::Tools, Zone::Nav]
                    }
                    (true, true) => vec![Zone::Main, Zone::Nav, Zone::Tools],
                    (true, false) => vec![Zone::Main, Zone::Nav],
                    (false, true) => vec![Zone::Main, Zone::Tools],
                    _ => vec![Zone::Main],
                };
                let at = zones.iter().position(|&z| z == self.zone).unwrap_or(0);
                let step = if key.code == BackTab {
                    zones.len() - 1
                } else {
                    1
                };
                self.zone = zones[(at + step) % zones.len()];
                if self.zone == Zone::Tools && matches!(self.page, 1 | 3) {
                    self.toolbar = 0;
                }
            }
            Up | Down | Home | End | PageUp | PageDown => {
                let delta = match key.code {
                    Up => -1,
                    Down => 1,
                    Home => isize::MIN,
                    End => isize::MAX,
                    PageUp => -(self.height as isize),
                    _ => self.height as isize,
                };
                self.step(delta, key.modifiers.contains(KeyModifiers::SHIFT));
            }
            Left if self.zone == Zone::Tools && self.toolbar > 0 => self.step(-1, false),
            Left => self.focus_nav(),
            Right if self.zone == Zone::Nav => self.zone = Zone::Main,
            Right if self.zone == Zone::Tools => self.step(1, false),
            Char('+' | '-') if self.page == 4 && self.zone == Zone::Main && self.cursor == 0 => {
                self.adjust(if key.code == Char('-') { -1 } else { 1 });
            }
            Enter => self.activate(),
            Char(' ') if self.page == 0 && self.zone == Zone::Main => self.drive.toggle(),
            Char(' ') if self.page == 1 && self.zone == Zone::Main => {
                if let Some(i) = self.current_job() {
                    self.pause(i);
                }
            }
            Char(' ') if self.page == 3 && self.zone == Zone::Main => {
                self.toggle_trash(self.cursor)
            }
            Char(' ') => self.activate(),
            Esc if self.zone != Zone::Main => self.zone = Zone::Main,
            Esc if self.page == 3 && self.drive.trash.iter().any(|e| e.checked) => {
                for entry in &mut self.drive.trash {
                    entry.checked = false;
                }
            }
            Esc | Backspace if self.page != 0 => self.open(0),
            Esc | Backspace => self.drive.back(),
            Char(c @ '1'..='5') => self.open((c as u8 - b'1').into()),
            Delete if self.page == 1 && self.zone == Zone::Main && !self.jobs.is_empty() => {
                self.confirm_remove();
            }
            _ => self.shortcut(key.code),
        }
    }

    fn adjust(&mut self, delta: i16) {
        self.limit = self.limit.saturating_add_signed(delta).clamp(1, 16);
    }

    pub fn mouse(&mut self, mouse: MouseEvent) {
        use MouseEventKind::*;
        if matches!(mouse.kind, ScrollDown | ScrollUp)
            && self
                .modal
                .as_ref()
                .is_some_and(|m| m.upload.is_some() || m.directory.is_some())
        {
            self.modal_key(if mouse.kind == ScrollDown {
                KeyCode::Down
            } else {
                KeyCode::Up
            });
            return;
        }
        let Some((_, target)) = self
            .hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains((mouse.column, mouse.row).into()))
            .copied()
        else {
            if self.modal.is_none() && matches!(mouse.kind, ScrollDown | ScrollUp) {
                self.scroll(mouse.kind);
            }
            return;
        };
        if matches!(mouse.kind, ScrollDown | ScrollUp) && self.modal.is_none() {
            if matches!(target, Target::Navigation(_)) {
                self.zone = Zone::Nav;
                self.step(if mouse.kind == ScrollDown { 1 } else { -1 }, false);
            } else {
                self.scroll(mouse.kind);
            }
            return;
        }
        if !matches!(mouse.kind, Down(MouseButton::Left | MouseButton::Right)) {
            return;
        }
        let previous = self.last_click.take();
        self.zone = Zone::Main;
        self.message.clear();
        match target {
            Target::Navigation(index) => self.switch_page(index.unwrap_or(self.page), Zone::Nav),
            Target::Page(index) => self.open(index),
            Target::Key(KeyCode::Esc) => self.modal_key(KeyCode::Esc),
            Target::Key(code) => self.shortcut(code),
            Target::Root => self.drive.go(View::new("")),
            Target::Pause(index) => self.pause(index),
            Target::ToggleRule(index) => {
                self.cursor = index + usize::from(self.conflict);
                self.rules[index].enabled = !self.rules[index].enabled;
            }
            Target::Conflict(index) => {
                self.resolution = index;
                if let Some(m) = &mut self.modal {
                    m.choice = usize::from(index != 1);
                }
            }
            Target::Button(index) => self.choose(index),
            Target::DirectoryRow(index) => {
                if let Some(d) = self.modal.as_mut().and_then(|m| m.directory.as_mut()) {
                    d.cursor = index;
                    d.buttons_focused = false;
                    self.modal_key(KeyCode::Enter);
                }
            }
            Target::UploadRow(index) | Target::UploadCheck(index) => {
                if let Some(upload) = self.modal.as_mut().and_then(|m| m.upload.as_mut()) {
                    upload.focus(index);
                    self.upload_key(if matches!(target, Target::UploadCheck(_)) {
                        KeyCode::Char(' ')
                    } else {
                        KeyCode::Enter
                    });
                }
            }
            Target::Row(index) | Target::Check(index) if self.page == 0 => {
                let delta = index as isize - self.drive.view.focus as isize;
                let shift = mouse.modifiers.contains(KeyModifiers::SHIFT);
                self.step(delta, shift);
                if !matches!(self.drive.row(index), Some(Row::Item(_))) {
                    if mouse.kind == Down(MouseButton::Left) && !shift {
                        self.enter_row();
                    }
                } else if mouse.kind == Down(MouseButton::Right) {
                    if self
                        .drive
                        .current()
                        .is_some_and(|i| !self.drive.selected.contains(&i.path))
                    {
                        self.drive.selected.clear();
                    }
                    self.shortcut(KeyCode::F(10));
                } else if matches!(target, Target::Check(_)) {
                    if !shift {
                        self.drive.toggle();
                    }
                } else if previous.is_some_and(|(time, row)| {
                    row == index && time.elapsed() < Duration::from_millis(400)
                }) {
                    self.enter_row();
                } else {
                    self.last_click = Some((Instant::now(), index));
                }
            }
            Target::Check(index) if self.page == 3 => self.toggle_trash(index),
            Target::Row(index) | Target::Check(index) => {
                self.cursor = index;
                self.activate();
            }
        }
    }
    fn scroll(&mut self, kind: MouseEventKind) {
        self.zone = Zone::Main;
        let delta = if kind == MouseEventKind::ScrollDown {
            3
        } else {
            -3
        };
        if self.page != 0 {
            self.step(delta, false);
            return;
        }
        let count = self.drive.row_count();
        let view = &mut self.drive.view;
        view.top = view
            .top
            .saturating_add_signed(delta)
            .min(count.saturating_sub(self.height));
        view.focus = view.focus.clamp(view.top, view.top + self.height - 1);
    }
}
