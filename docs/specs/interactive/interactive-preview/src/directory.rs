//! 目标选择器独立于文件页，只在确认时把当前目录交给对应操作。
use crate::{
    app::{App, Modal},
    model::{Drive, Item, View},
};
use crossterm::event::KeyCode;
use std::path::{Component, Path, PathBuf};

pub struct Directory {
    pub path: String,
    pub cursor: usize,
    pub buttons_focused: bool,
    pub server: bool,
    pub rows: Vec<PathBuf>,
    folders: Vec<PathBuf>,
}

// 服务端使用原生路径，示例树只依赖启动目录，不枚举真实磁盘。
fn server_folders(base: &Path) -> Vec<PathBuf> {
    let root = base.ancestors().last().unwrap_or(base);
    let mut folders: Vec<_> = Drive::local()
        .files
        .iter()
        .filter(|f| f.folder())
        .map(|f| root.join(f.path.trim_start_matches('/')))
        .collect();
    folders.extend(["下载", "图片", "文档", "文档/归档"].map(|s| base.join(s)));
    folders
}

impl Directory {
    pub fn has_parent(&self) -> bool {
        Path::new(&self.path).parent().is_some()
    }

    fn visit(&mut self, path: PathBuf) {
        let prev = Path::new(&self.path);
        self.rows.clear();
        self.rows.extend(path.parent().map(Path::to_owned));
        self.rows.extend(
            self.folders
                .iter()
                .filter(|p| p.parent() == Some(&path))
                .cloned(),
        );
        self.cursor = self
            .rows
            .iter()
            .position(|p| p == prev)
            .unwrap_or_else(|| usize::from(path.parent().is_some() && self.rows.len() > 1));
        self.path = path.display().to_string();
        self.buttons_focused = false;
    }

    fn locate(&mut self, value: &str) -> Result<(), &'static str> {
        let path = resolve(&self.path, value, self.server)?;
        if self.server {
            // 手动指定的模拟位置也可以逐级返回和重新进入。
            self.folders.extend(path.ancestors().map(Path::to_owned));
            self.folders.sort();
            self.folders.dedup();
        } else if path != Path::new("/") && !self.folders.contains(&path) {
            return Err("找不到该云端目录，请检查路径");
        }
        self.visit(path);
        Ok(())
    }
}

fn resolve(base: &str, value: &str, server: bool) -> Result<PathBuf, &'static str> {
    if value.is_empty() || (!server && value.contains(['\\', ':'])) {
        return Err("请输入有效的目录路径");
    }
    let mut path = PathBuf::new();
    for part in Path::new(base).join(value).components() {
        match part {
            Component::ParentDir => {
                path.pop();
            }
            Component::CurDir => {}
            _ => path.push(part),
        }
    }
    if server {
        if !path.is_absolute() {
            return Err("请输入有效的服务端路径");
        }
        Ok(path)
    } else {
        Ok(path.to_string_lossy().replace('\\', "/").into())
    }
}

impl App {
    pub fn destination(&self, title: &'static str, path: &str) -> Modal {
        let confirm = match title {
            "复制" => "确认复制",
            "移动" => "确认移动",
            "↓ 下载到本地" => "开始下载",
            _ => "选用此目录",
        };
        let server = title == "↓ 下载到本地";
        let folders = if server {
            server_folders(Path::new(path))
        } else {
            self.drive
                .files
                .iter()
                .filter(|f| f.folder())
                .map(|f| PathBuf::from(&f.path))
                .collect()
        };
        let mut d = Directory {
            path: String::new(),
            cursor: 0,
            buttons_focused: false,
            server,
            rows: vec![],
            folders,
        };
        if server {
            d.folders
                .extend(Path::new(path).ancestors().map(Path::to_owned));
            d.folders.sort();
            d.folders.dedup();
        }
        d.visit(path.into());
        let mut modal = Modal::new(title, vec![], vec!["手动输入路径", "取消", confirm]);
        modal.directory = Some(Box::new(d));
        modal
    }

    pub fn directory_key(&mut self, key: KeyCode) {
        use KeyCode::*;
        let Some(m) = &mut self.modal else { return };
        let Some(d) = &mut m.directory else { return };
        let n = m.buttons.len();
        match key {
            Up | Down | Home | End | PageUp | PageDown => {
                d.buttons_focused = false;
                let step = match key {
                    Up => -1,
                    Down => 1,
                    Home => isize::MIN,
                    End => isize::MAX,
                    PageUp => -5,
                    _ => 5,
                };
                d.cursor = d
                    .cursor
                    .saturating_add_signed(step)
                    .min(d.rows.len().saturating_sub(1));
            }
            Tab | BackTab if !d.buttons_focused => {
                d.buttons_focused = true;
                m.choice = if key == Tab { n - 1 } else { 0 };
            }
            Tab | BackTab | Left | Right if d.buttons_focused => {
                let next = matches!(key, Tab | Right);
                if (key == Tab && m.choice == n - 1) || (key == BackTab && m.choice == 0) {
                    d.buttons_focused = false;
                } else {
                    m.choice = (m.choice + if next { 1 } else { n - 1 }) % n;
                }
            }
            Enter if d.buttons_focused => {
                let i = m.choice;
                self.choose(i);
            }
            Backspace | Left if d.has_parent() => d.visit(d.rows[0].clone()),
            Enter | Right => {
                if let Some(path) = d.rows.get(d.cursor) {
                    d.visit(path.clone());
                }
            }
            _ => {}
        }
    }

    pub fn edit_path(&mut self, previous: Modal) {
        let base = if let Some(d) = &previous.directory {
            &d.path
        } else {
            previous.upload.as_ref().unwrap().local.view.display_dir()
        };
        let mut edit = Modal::new("手动输入路径", vec![base.to_owned()], vec!["返回", "定位"]);
        edit.previous = Some(Box::new(previous));
        edit.input = Some(String::new());
        edit.choice = 1;
        self.modal = Some(edit);
    }

    pub fn locate_path(&mut self, mut edit: Modal) {
        let previous = edit.previous.as_mut().unwrap();
        let value = edit.input.as_deref().unwrap_or_default().trim();
        let result = if let Some(d) = &mut previous.directory {
            d.locate(value)
        } else {
            let u = previous.upload.as_mut().unwrap();
            locate_source(&mut u.local, value).map(|_| u.buttons_focused = false)
        };
        match result {
            Ok(()) => self.modal = edit.previous.map(|p| *p),
            Err(msg) => {
                edit.error = msg.into();
                self.modal = Some(edit);
            }
        }
    }
}

fn locate_source(local: &mut Drive, value: &str) -> Result<(), &'static str> {
    let path = resolve(local.view.display_dir(), value, false)?;
    let dir = path.to_string_lossy();
    let mut view = View::new(dir.trim_end_matches('/'));
    if !view.dir.is_empty()
        && !local
            .files
            .iter()
            .any(|f| f.path == view.dir && Item::folder(f))
    {
        return Err("找不到该本地目录，请检查路径");
    }
    view.focus = view.first_item();
    local.go(view);
    Ok(())
}
