//! 本地选择与云端重名检查使用独立的步骤。所有路径和任务仅用于演示。
use crate::{
    app::{App, Modal},
    model::{Drive, Item, Job, Row, View},
};
use crossterm::event::KeyCode;
use std::collections::HashSet;

pub struct Upload {
    pub local: Drive,
    pub dest: String,
    // 本地目录切换不清空已经勾选的来源。
    pub selected: Vec<Item>,
    pub review: Vec<Plan>,
    pub review_cursor: usize,
    pub buttons_focused: bool,
}

pub struct Plan {
    pub name: String,
    pub conflict: bool,
    pub skip: bool,
}

impl Modal {
    pub fn upload_picker(dest: &str) -> Self {
        let mut modal = Self::new(
            "选择本地文件",
            vec![],
            vec!["手动输入路径", "更改目标", "取消", "下一步"],
        );
        modal.choice = 3;
        modal.upload = Some(Box::new(Upload {
            local: Drive::local(),
            dest: dest.into(),
            selected: vec![],
            review: vec![],
            review_cursor: 0,
            buttons_focused: false,
        }));
        modal
    }
}

impl Upload {
    pub fn reviewing(&self) -> bool {
        !self.review.is_empty()
    }
    pub fn cursor(&self) -> usize {
        if self.reviewing() {
            self.review_cursor
        } else {
            self.local.view.focus
        }
    }
    pub fn focus(&mut self, index: usize) {
        self.buttons_focused = false;
        if self.reviewing() {
            self.review_cursor = index.min(self.review.len() - 1);
        } else {
            self.local.view.focus = index.min(self.local.row_count().saturating_sub(1));
        }
    }
    pub fn count(&self) -> usize {
        self.review.iter().filter(|plan| !plan.skip).count()
    }

    fn toggle(&mut self) -> Result<(), &'static str> {
        if self.reviewing() {
            let plan = &mut self.review[self.review_cursor];
            if plan.conflict {
                plan.skip = !plan.skip;
            }
            return Ok(());
        }
        let Some(item) = self.local.current() else {
            return Ok(());
        };
        if let Some(i) = self.selected.iter().position(|v| v.path == item.path) {
            self.selected.remove(i);
        } else {
            let contains = |folder: &Item, child: &Item| {
                folder.folder()
                    && child
                        .path
                        .strip_prefix(&folder.path)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            };
            if self
                .selected
                .iter()
                .any(|v| contains(v, item) || contains(item, v))
            {
                return Err("已选中上级目录或其中的条目，请先取消重复勾选");
            }
            self.selected.push(item.clone());
        }
        Ok(())
    }

    fn enter(&mut self) -> Result<(), &'static str> {
        if self.reviewing() {
            return self.toggle();
        }
        match self.local.row(self.local.view.focus) {
            Some(Row::Parent) => self.local.up(),
            Some(Row::Item(i)) if self.local.files[i].folder() => {
                let mut view = View::new(&self.local.files[i].path);
                view.focus = 1;
                self.local.go(view);
            }
            _ => return self.toggle(),
        }
        Ok(())
    }

    pub fn prepare(&mut self, cloud: &Drive, jobs: &[Job]) {
        let mut names: HashSet<String> = cloud
            .files
            .iter()
            .filter(|item| item.parent() == self.dest.trim_end_matches('/'))
            .map(|item| item.name().to_owned())
            .chain(
                jobs.iter()
                    .filter(|j| j.upload && j.dest == self.dest)
                    .map(|j| j.name.clone()),
            )
            .collect();
        // 预留原名，避免生成的副本名与后续选中的文件相撞。
        let originals: HashSet<_> = self.selected.iter().map(Item::name).collect();
        self.review = self
            .selected
            .iter()
            .map(|item| {
                let mut name = item.name().to_owned();
                let conflict = !names.insert(name.clone());
                if conflict {
                    let (stem, ext) = match item.name().rsplit_once('.') {
                        Some((stem, ext)) if !item.folder() && !stem.is_empty() => {
                            (stem, format!(".{ext}"))
                        }
                        _ => (item.name(), String::new()),
                    };
                    for i in 1.. {
                        name = format!("{stem} ({i}){ext}");
                        if !originals.contains(name.as_str()) && names.insert(name.clone()) {
                            break;
                        }
                    }
                }
                Plan {
                    name,
                    conflict,
                    skip: conflict,
                }
            })
            .collect();
        self.review_cursor = self
            .review
            .iter()
            .position(|plan| plan.conflict)
            .unwrap_or_default();
        self.buttons_focused = true;
    }
}

impl App {
    pub fn upload_key(&mut self, key: KeyCode) {
        use KeyCode::*;
        let Some(modal) = &mut self.modal else { return };
        let Some(u) = &mut modal.upload else { return };
        modal.error.clear();
        let n = modal.buttons.len();
        match key {
            Up | Down | Home | End | PageUp | PageDown => {
                let delta = match key {
                    Up => -1,
                    Down => 1,
                    Home => isize::MIN,
                    End => isize::MAX,
                    PageUp => -6,
                    _ => 6,
                };
                u.focus(u.cursor().saturating_add_signed(delta));
            }
            Left | Right if u.buttons_focused || u.reviewing() => {
                u.buttons_focused = true;
                modal.choice = (modal.choice + if key == Left { n - 1 } else { 1 }) % n;
            }
            Tab | BackTab => {
                if !u.buttons_focused {
                    u.buttons_focused = true;
                    modal.choice = if key == Tab { n - 1 } else { 0 };
                } else if (key == Tab && modal.choice == n - 1)
                    || (key == BackTab && modal.choice == 0)
                {
                    u.buttons_focused = false;
                } else {
                    modal.choice = if key == Tab {
                        modal.choice + 1
                    } else {
                        modal.choice - 1
                    };
                }
            }
            Backspace | Left => {
                u.buttons_focused = false;
                u.local.up();
            }
            Right if u.local.current().is_some_and(Item::folder) => {
                if let Err(msg) = u.enter() {
                    modal.error = msg.into();
                }
            }
            Enter if u.buttons_focused => {
                let i = modal.choice;
                self.choose(i);
            }
            Enter | Char(' ') => {
                u.buttons_focused = false;
                let result = if key == Enter { u.enter() } else { u.toggle() };
                if let Err(msg) = result {
                    modal.error = msg.into();
                }
            }
            _ => {}
        }
    }

    pub fn upload_action(&mut self, mut modal: Modal, action: &str) {
        let Some(u) = &mut modal.upload else { return };
        modal.error.clear();
        match action {
            "下一步" if u.selected.is_empty() => {
                modal.error = "请先用空格勾选文件或目录".into();
                u.buttons_focused = false;
            }
            "下一步" => {
                u.prepare(&self.drive, &self.jobs);
                modal.title = "确认上传";
                modal.buttons = vec!["返回选择", "更改目标", "取消", "上传"];
                modal.choice = 2;
            }
            "返回选择" => {
                u.review.clear();
                u.buttons_focused = false;
                modal.title = "选择本地文件";
                modal.buttons = vec!["手动输入路径", "更改目标", "取消", "下一步"];
                modal.choice = 3;
            }
            "上传" if u.count() == 0 => {
                modal.error = "全部已跳过，可按空格保留两份或返回选择".into()
            }
            "上传" => {
                for (source, plan) in u.selected.iter().zip(&u.review) {
                    if !plan.skip {
                        self.jobs
                            .push(Job::new(&plan.name, &source.size, &u.dest, true, 0));
                    }
                }
                self.message = format!(
                    "已加入上传队列 · {} 项，跳过 {} 项",
                    u.count(),
                    u.review.len() - u.count()
                );
                return;
            }
            _ => return,
        }
        self.modal = Some(modal);
    }
}
