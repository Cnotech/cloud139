//! 预览使用的内存数据。所有路径仅用作示例。
use crate::trash::TrashEntry;
use std::collections::HashSet;

#[derive(Clone)]
pub struct Item {
    pub path: String,
    pub size: String,
    pub date: String,
}

impl Item {
    pub fn new(path: impl Into<String>, size: &str) -> Self {
        Self {
            path: path.into(),
            size: size.into(),
            date: "2026-12-24 10:00:00".into(),
        }
    }
    pub fn folder(&self) -> bool {
        self.size == "-"
    }
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }
    pub fn parent(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(parent, _)| parent)
    }
    pub fn icon(&self) -> &'static str {
        if self.folder() {
            return "📁";
        }
        match self.name().rsplit('.').next() {
            Some("txt" | "md") => "📝",
            Some("xlsx" | "csv") => "📊",
            Some("pdf") => "📕",
            Some("zip") => "📦",
            Some("png" | "jpg") => "📷",
            Some("mp4" | "mov") => "🎬",
            _ => "📄",
        }
    }
}

pub fn samples() -> Vec<Item> {
    let mut files = vec![
        Item::new("/项目", "-"),
        Item::new("/照片", "-"),
        Item::new("/个人文档", "-"),
        Item::new("/云盘使用说明.pdf", "1.2 MB"),
        Item::new("/照片/冬日街景.jpg", "5.7 MB"),
        Item::new("/个人文档/会议记录.txt", "9 KB"),
    ];
    for (name, size, stamp) in [
        ("设计素材", "-", "23 16:42:05"),
        ("会议记录", "-", "23 11:25:18"),
        ("产品文档", "-", "22 18:36:40"),
        ("交付归档", "-", "21 09:12:06"),
        ("项目计划书.docx", "2.4 MB", "23 16:08:28"),
        ("会议记录.txt", "16 KB", "21 14:30:19"),
        ("预算表.xlsx", "42 KB", "20 17:20:00"),
        ("界面设计稿.png", "8.6 MB", "20 15:42:08"),
        ("产品演示.mp4", "128 MB", "19 11:24:32"),
        ("需求说明书.pdf", "3.2 MB", "18 09:55:14"),
        ("README.md", "6 KB", "17 14:08:52"),
        ("素材备份.zip", "56 MB", "16 10:42:29"),
        ("版本更新日志.md", "11 KB", "15 18:30:10"),
        ("用户调研报告.pdf", "4.3 MB", "15 10:05:36"),
        ("原型评审纪要.docx", "324 KB", "14 16:45:12"),
        ("里程碑计划.xlsx", "75 KB", "14 08:27:42"),
        ("发布检查清单.md", "8 KB", "12 17:44:02"),
        ("交互流程图.png", "1.8 MB", "11 13:15:20"),
        ("项目演示文稿.pptx", "27 MB", "09 17:10:48"),
        ("团队周报.pdf", "1.5 MB", "08 10:12:45"),
    ] {
        let mut file = Item::new(format!("/项目/{name}"), size);
        file.date = format!("2026-12-{stamp}");
        if file.folder() {
            files.push(Item::new(format!("{}/说明.txt", file.path), "1 KB"));
        }
        files.push(file);
    }
    for i in 1..=210 {
        files.push(Item::new(format!("/项目/项目日报_{i:03}.md"), "12 KB"));
    }
    files
}

#[derive(Default, Clone)]
pub struct View {
    pub dir: String,
    pub query: String,
    pub focus: usize,
    pub top: usize,
    pub loaded: usize,
}

impl View {
    pub fn new(dir: &str) -> Self {
        Self {
            dir: dir.into(),
            loaded: 100,
            ..Self::default()
        }
    }
    pub fn display_dir(&self) -> &str {
        if self.dir.is_empty() { "/" } else { &self.dir }
    }

    pub fn first_item(&self) -> usize {
        usize::from(!self.dir.is_empty() && self.query.is_empty())
    }
}

// 光标和滚动位置按显示行计算，分页和勾选只使用真实文件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Parent,
    Item(usize),
    More,
}

pub struct Drive {
    pub files: Vec<Item>,
    pub trash: Vec<TrashEntry>,
    next_trash_id: usize,
    pub view: View,
    pub rows: Vec<usize>,
    pub selected: HashSet<String>,
    history: Vec<View>,
}

impl Drive {
    pub fn new() -> Self {
        let trash = TrashEntry::samples();
        let mut state = Self {
            files: samples(),
            next_trash_id: trash.len() + 1,
            trash,
            view: View {
                focus: 6,
                ..View::new("/项目")
            },
            selected: HashSet::from(["/项目/会议记录.txt".into()]),
            history: vec![],
            rows: vec![],
        };
        state.refresh();
        state
    }

    // 选择器使用独立的示例文件树，不访问运行演示的计算机。
    pub fn local() -> Self {
        let files = [
            ("/Users", "-"),
            ("/Users/demo", "-"),
            ("/Users/demo/Desktop", "-"),
            ("/Users/demo/Documents", "-"),
            ("/Users/demo/Downloads", "-"),
            ("/Users/demo/Pictures", "-"),
            ("/Users/demo/Documents/项目计划书.docx", "2.4 MB"),
            ("/Users/demo/Documents/报价单.pdf", "1.4 MB"),
            ("/Users/demo/Downloads/参考资料.zip", "38 MB"),
            ("/Users/demo/Desktop/拍摄素材", "-"),
            ("/Users/demo/Desktop/交付包", "-"),
            ("/Users/demo/Desktop/项目周报.pdf", "2.1 MB"),
            ("/Users/demo/Desktop/现场照片.jpg", "4.2 MB"),
            ("/Users/demo/Desktop/预算表.xlsx", "48 KB"),
            ("/Users/demo/Desktop/拍摄素材/精选", "-"),
            ("/Users/demo/Desktop/拍摄素材/花絮.mov", "218 MB"),
            ("/Users/demo/Desktop/拍摄素材/精选/封面.jpg", "3.8 MB"),
            ("/Users/demo/Desktop/交付包/项目周报.pdf", "1.8 MB"),
            ("/Users/demo/Desktop/交付包/交付清单.txt", "12 KB"),
        ]
        .into_iter()
        .map(|(path, size)| Item::new(path, size))
        .collect();
        let mut local = Self {
            files,
            trash: vec![],
            next_trash_id: 1,
            rows: vec![],
            history: vec![],
            selected: HashSet::new(),
            view: View {
                focus: 1,
                ..View::new("/Users/demo/Desktop")
            },
        };
        local.refresh();
        local
    }

    pub fn refresh(&mut self) {
        let view = &mut self.view;
        let query = view.query.to_lowercase();
        self.rows = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                if query.is_empty() {
                    item.parent() == view.dir
                } else {
                    item.name().to_lowercase().contains(&query)
                }
            })
            .map(|(index, _)| index)
            .collect();
        self.view.focus = self.view.focus.min(self.row_count().saturating_sub(1));
        self.selected
            .retain(|path| self.rows.iter().any(|&i| self.files[i].path == *path));
    }

    pub fn go(&mut self, view: View) {
        self.history.push(std::mem::replace(&mut self.view, view));
        self.selected.clear();
        self.refresh();
    }

    pub fn back(&mut self) {
        self.view = self.history.pop().unwrap_or_else(|| View::new(""));
        self.selected.clear();
        self.refresh();
    }

    pub fn up(&mut self) {
        let Some((parent, _)) = self.view.dir.rsplit_once('/') else {
            return;
        };
        if self
            .history
            .last()
            .is_some_and(|v| v.query.is_empty() && v.dir == parent)
        {
            self.back();
        } else {
            // 可能从搜索结果跳入深层目录，历史记录不一定是实际父目录。
            let dir = self.view.dir.clone();
            self.view = View::new(parent);
            self.selected.clear();
            self.refresh();
            self.focus_path(&dir);
        }
    }

    pub fn focus_path(&mut self, path: &str) {
        if let Some(i) = self.rows.iter().position(|&i| self.files[i].path == path) {
            self.view.loaded = self.view.loaded.max((i / 100 + 1) * 100);
            self.view.focus = self.view.first_item() + i;
        }
    }

    pub fn count(&self) -> usize {
        self.rows.len().min(self.view.loaded)
    }
    pub fn more(&self) -> bool {
        self.count() < self.rows.len()
    }
    pub fn row_count(&self) -> usize {
        self.view.first_item() + self.count() + usize::from(self.more())
    }
    pub fn row(&self, index: usize) -> Option<Row> {
        let Some(i) = index.checked_sub(self.view.first_item()) else {
            return Some(Row::Parent);
        };
        if i < self.count() {
            Some(Row::Item(self.rows[i]))
        } else if i == self.count() && self.more() {
            Some(Row::More)
        } else {
            None
        }
    }
    pub fn current(&self) -> Option<&Item> {
        match self.row(self.view.focus)? {
            Row::Item(i) => Some(&self.files[i]),
            _ => None,
        }
    }

    pub fn targets(&self) -> Vec<Item> {
        if self.selected.is_empty() {
            return self.current().cloned().into_iter().collect();
        }
        self.rows
            .iter()
            .map(|&i| &self.files[i])
            .filter(|item| self.selected.contains(&item.path))
            .cloned()
            .collect()
    }

    pub fn toggle(&mut self) {
        if let Some(item) = self.current() {
            let path = item.path.clone();
            if !self.selected.remove(&path) {
                self.selected.insert(path);
            }
        }
    }

    pub fn insert(&mut self, item: Item) {
        if !self.files.iter().any(|file| file.path == item.path) {
            self.files.insert(0, item);
            self.refresh();
        }
    }

    // 检查整批目标后再修改目录树，同名或移动到自身时保留原状。
    pub fn change(
        &mut self,
        action: &str,
        input: &str,
        items: &[Item],
    ) -> Result<(), &'static str> {
        let mut paths: HashSet<_> = self.files.iter().map(|i| i.path.clone()).collect();
        let mut changes = Vec::new();
        let name = input.trim();
        let dir = name.trim_end_matches('/');
        if matches!(action, "移动" | "复制")
            && (!name.starts_with('/')
                || !(dir.is_empty()
                    || self
                        .files
                        .iter()
                        .any(|file| file.path == dir && file.folder())))
        {
            return Err("请输入已有云端目录的绝对路径");
        }
        if matches!(action, "新建目录" | "重命名")
            && (name.is_empty() || name.contains(['/', '\\']) || matches!(name, "." | ".."))
        {
            return Err("请输入有效名称");
        }
        if action == "新建目录" {
            let path = format!("{}/{name}", self.view.dir);
            if paths.contains(&path) {
                return Err("该名称已存在");
            }
            self.insert(Item::new(path, "-"));
            self.view.focus = self.view.first_item();
            return Ok(());
        }
        for item in items {
            let prefix = format!("{}/", item.path);
            if items
                .iter()
                .any(|parent| item.path.starts_with(&format!("{}/", parent.path)))
            {
                continue;
            }
            let dest = match action {
                "重命名" => format!("{}/{name}", item.parent()),
                "移入回收站" => String::new(),
                _ => format!("{dir}/{}", item.name()),
            };
            if !dest.is_empty() && (dest.starts_with(&prefix) || !paths.insert(dest.clone())) {
                return Err("目标重名或位于源目录内");
            }
            changes.push((item.path.clone(), dest));
        }
        for (old, new) in changes {
            let prefix = format!("{old}/");
            let matches = |file: &Item| file.path == old || file.path.starts_with(&prefix);
            if action == "移入回收站" {
                let contents = self
                    .files
                    .iter()
                    .filter(|file| file.path.starts_with(&prefix))
                    .cloned()
                    .collect();
                if let Some(item) = self.files.iter().find(|file| file.path == old) {
                    self.trash
                        .push(TrashEntry::new(self.next_trash_id, item.clone(), contents));
                    self.next_trash_id += 1;
                    self.files.retain(|file| !matches(file));
                }
            } else {
                let mut replacements = self
                    .files
                    .iter()
                    .filter(|file| matches(file))
                    .cloned()
                    .collect::<Vec<_>>();
                for file in &mut replacements {
                    file.path.replace_range(..old.len(), &new);
                }
                if action != "复制" {
                    self.files.retain(|file| !matches(file));
                }
                self.files.extend(replacements);
            }
        }
        self.selected
            .retain(|path| !items.iter().any(|item| item.path == *path));
        self.refresh();
        Ok(())
    }
}

pub struct Job {
    pub name: String,
    pub upload: bool,
    pub dest: String,
    pub progress: u16,
    pub paused: bool,
    pub transferred: &'static str,
    pub speed: &'static str,
    pub time: &'static str,
    pub size: String,
}

impl Job {
    pub fn new(name: &str, size: &str, dest: &str, upload: bool, progress: u16) -> Self {
        Self {
            name: name.into(),
            size: size.into(),
            dest: dest.into(),
            upload,
            progress,
            paused: false,
            transferred: "0",
            speed: "0 MB/s",
            time: "--:--",
        }
    }
    pub fn samples() -> Vec<Self> {
        [
            (
                "品牌视觉规范.zip",
                "268 MB",
                "/项目/设计素材",
                true,
                380,
                "102",
                "8.3 MB/s",
                "00:20",
                false,
            ),
            (
                "产品介绍.mov",
                "1200 MB",
                "~/Downloads",
                false,
                640,
                "768",
                "16.0 MB/s",
                "00:27",
                false,
            ),
            (
                "拍摄素材.zip",
                "400 MB",
                "~/Downloads",
                false,
                210,
                "84",
                "4.2 MB/s",
                "01:15",
                true,
            ),
            (
                "项目计划书.docx",
                "2.4 MB",
                "/项目",
                true,
                1000,
                "",
                "",
                "14:32",
                false,
            ),
            (
                "会议记录.txt",
                "16 KB",
                "~/Downloads",
                false,
                1000,
                "",
                "",
                "14:08",
                false,
            ),
        ]
        .into_iter()
        .map(
            |(name, size, dest, up, progress, transferred, speed, time, paused)| Self {
                transferred,
                speed,
                time,
                paused,
                ..Self::new(name, size, dest, up, progress)
            },
        )
        .collect()
    }

    pub fn group(&self) -> &'static str {
        if self.progress == 1000 {
            "已完成"
        } else if self.paused {
            "已暂停"
        } else {
            "进行中"
        }
    }

    pub fn active(&self) -> bool {
        !self.paused && self.progress < 1000
    }
}

pub struct Rule {
    pub name: &'static str,
    pub source: &'static str,
    pub dest: &'static str,
    pub interval: &'static str,
    pub last: &'static str,
    pub enabled: bool,
}

impl Rule {
    pub fn samples() -> [Self; 3] {
        [
            (
                "项目备份",
                "~/Projects",
                "/项目",
                "每 15 分钟",
                "14:30",
                true,
            ),
            (
                "个人文档",
                "~/Documents",
                "/个人文档",
                "每小时",
                "14:00",
                true,
            ),
            (
                "相机归档",
                "~/Pictures",
                "/照片",
                "每天 22:00",
                "昨天 22:00",
                false,
            ),
        ]
        .map(|(name, source, dest, interval, last, enabled)| Self {
            name,
            source,
            dest,
            interval,
            last,
            enabled,
        })
    }
}
